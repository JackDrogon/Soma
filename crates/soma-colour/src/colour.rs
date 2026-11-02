//! Shared colour values, tmux encodings and palette conversions from `colour.c`.
use core::str;
use std::fmt;

use soma_text::float::hex_float_magnitude;
use soma_text::strtonum;
use soma_text::utf8::bytes::is_c_space;

use crate::palette_conversions::{nearest_palette_index, palette_rgb, palette_to_sixteen, unpack_rgb};
use crate::theme::ClientTheme;
use crate::x11_colours::X11_COLOURS;

/// An integer, name or byte string that does not denote any colour.
/// A data-free parse failure; it neither owns input bytes nor carries a fallback colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidColour;

/// One of the eight standard ANSI colours, in SGR order (`30 + index`).
///
/// A copied value corresponding to tmux's basic colour numbers 0-7.
/// `repr(u8)` makes `Black` the all-zero value; see [`Colour`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AnsiColour {
    /// Palette index 0, selected by foreground SGR 30 or background SGR 40.
    Black,
    /// Palette index 1, selected by foreground SGR 31 or background SGR 41.
    Red,
    /// Palette index 2, selected by foreground SGR 32 or background SGR 42.
    Green,
    /// Palette index 3, selected by foreground SGR 33 or background SGR 43.
    Yellow,
    /// Palette index 4, selected by foreground SGR 34 or background SGR 44.
    Blue,
    /// Palette index 5, selected by foreground SGR 35 or background SGR 45.
    Magenta,
    /// Palette index 6, selected by foreground SGR 36 or background SGR 46.
    Cyan,
    /// Palette index 7, selected by foreground SGR 37 or background SGR 47.
    White,
}

impl AnsiColour {
    /// Every colour, indexed by its SGR offset.
    pub const ALL: [Self; 8] =
        [Self::Black, Self::Red, Self::Green, Self::Yellow, Self::Blue, Self::Magenta, Self::Cyan, Self::White];

    /// The SGR offset, which is also the palette entry of the normal variant.
    #[inline]
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// The canonical lowercase name used by tmux's `colour_tostring()`.
    #[must_use]
    const fn name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Red => "red",
            Self::Green => "green",
            Self::Yellow => "yellow",
            Self::Blue => "blue",
            Self::Magenta => "magenta",
            Self::Cyan => "cyan",
            Self::White => "white",
        }
    }
}

impl TryFrom<u8> for AnsiColour {
    type Error = InvalidColour;

    /// Decodes a basic ANSI palette index; indices outside 0-7 are invalid.
    #[inline]
    fn try_from(index: u8) -> Result<Self, InvalidColour> {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .ok_or(InvalidColour)
    }
}

/// One immutable entry of tmux's `colour_theme_table`: a name, borrowed static
/// option names and the basic ANSI fallback used without a resolved client theme.
struct ThemeColourEntry {
    name: &'static str,
    dark_option: &'static str,
    light_option: &'static str,
    /// Used when themes are off or the value cannot be resolved.
    terminal_colour: AnsiColour,
}

/// A colour chosen by the client's light/dark theme rather than fixed in advance.
/// A copied slot identity in tmux's `colour_theme_table`, never a resolved RGB value.
/// Its discriminant indexes both the table and the client's resolved theme colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeColour {
    /// Resolves `themeblack` through the active theme's black option.
    Black,
    /// Resolves `themewhite` through the active theme's white option.
    White,
    /// Resolves `themelightgrey` through the active theme's light-grey option.
    LightGrey,
    /// Resolves `themedarkgrey` through the active theme's dark-grey option.
    DarkGrey,
    /// Resolves `themegreen` through the active theme's green option.
    Green,
    /// Resolves `themeyellow` through the active theme's yellow option.
    Yellow,
    /// Resolves `themered` through the active theme's red option.
    Red,
    /// Resolves `themeblue` through the active theme's blue option.
    Blue,
    /// Resolves `themecyan` through the active theme's cyan option.
    Cyan,
    /// Resolves `thememagenta` through the active theme's magenta option.
    Magenta,
}

/// Indexed by `ThemeColour as usize`.
const THEME_COLOUR_TABLE: [ThemeColourEntry; ThemeColour::COUNT] = [
    ThemeColourEntry {
        name: "themeblack",
        dark_option: "dark-theme-black",
        light_option: "light-theme-black",
        terminal_colour: AnsiColour::Black,
    },
    ThemeColourEntry {
        name: "themewhite",
        dark_option: "dark-theme-white",
        light_option: "light-theme-white",
        terminal_colour: AnsiColour::White,
    },
    ThemeColourEntry {
        name: "themelightgrey",
        dark_option: "dark-theme-light-grey",
        light_option: "light-theme-light-grey",
        terminal_colour: AnsiColour::White,
    },
    ThemeColourEntry {
        name: "themedarkgrey",
        dark_option: "dark-theme-dark-grey",
        light_option: "light-theme-dark-grey",
        terminal_colour: AnsiColour::Black,
    },
    ThemeColourEntry {
        name: "themegreen",
        dark_option: "dark-theme-green",
        light_option: "light-theme-green",
        terminal_colour: AnsiColour::Green,
    },
    ThemeColourEntry {
        name: "themeyellow",
        dark_option: "dark-theme-yellow",
        light_option: "light-theme-yellow",
        terminal_colour: AnsiColour::Yellow,
    },
    ThemeColourEntry {
        name: "themered",
        dark_option: "dark-theme-red",
        light_option: "light-theme-red",
        terminal_colour: AnsiColour::Red,
    },
    ThemeColourEntry {
        name: "themeblue",
        dark_option: "dark-theme-blue",
        light_option: "light-theme-blue",
        terminal_colour: AnsiColour::Blue,
    },
    ThemeColourEntry {
        name: "themecyan",
        dark_option: "dark-theme-cyan",
        light_option: "light-theme-cyan",
        terminal_colour: AnsiColour::Cyan,
    },
    ThemeColourEntry {
        name: "thememagenta",
        dark_option: "dark-theme-magenta",
        light_option: "light-theme-magenta",
        terminal_colour: AnsiColour::Magenta,
    },
];

impl ThemeColour {
    /// Number of slots in tmux's theme table and each client's resolved theme palette.
    pub const COUNT: usize = 10;

    /// Every theme colour, indexed by [`index`](Self::index).
    pub const ALL: [Self; Self::COUNT] = [
        Self::Black,
        Self::White,
        Self::LightGrey,
        Self::DarkGrey,
        Self::Green,
        Self::Yellow,
        Self::Red,
        Self::Blue,
        Self::Cyan,
        Self::Magenta,
    ];

    /// Position in a client's resolved theme colours (`Client::theme_colours`).
    #[inline]
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    const fn entry(self) -> &'static ThemeColourEntry {
        &THEME_COLOUR_TABLE[self.index()]
    }

    /// The option holding this colour's value under `theme`; an unknown theme reads the dark one.
    /// Port of `colour_theme_option()` for a valid theme slot; does not read options.
    #[inline]
    #[must_use]
    pub fn option_name(self, theme: ClientTheme) -> &'static str {
        if theme == ClientTheme::THEME_LIGHT {
            self.entry()
                .light_option
        } else {
            self.entry()
                .dark_option
        }
    }

    /// The fixed colour used when themes are off or the theme value is unusable.
    #[inline]
    #[must_use]
    pub const fn terminal_colour(self) -> AnsiColour {
        self.entry()
            .terminal_colour
    }
}

impl TryFrom<u8> for ThemeColour {
    type Error = InvalidColour;

    /// Decodes an index in tmux's theme table; values outside its ten slots fail.
    #[inline]
    fn try_from(index: u8) -> Result<Self, InvalidColour> {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .ok_or(InvalidColour)
    }
}

/// A colour as tmux stores it in cells, styles, options and palettes.
///
/// A copied value that converts losslessly to and from the C integer encoding
/// (`From<Colour> for i32`, `TryFrom<i32>`), including `-1`
/// ([`Unset`](Colour::Unset)).
///
/// `repr(u8)` retains the all-zero representation `Basic(Black)`, matching C
/// encoding `0`. Each variant carries only its own valid colour payload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Colour {
    /// SGR 30-37 / 40-47.
    Basic(AnsiColour),
    /// SGR 39 / 49: whatever the pane or style default resolves to.
    #[default]
    Default,
    /// The outer terminal's own default, bypassing pane and style defaults.
    Terminal,
    /// The aixterm bright colours, SGR 90-97 / 100-107.
    Bright(AnsiColour),
    /// An entry of the 256-colour palette.
    Palette(u8),
    /// 24-bit colour: red, green, blue.
    Rgb(u8, u8, u8),
    /// Resolved per client from its theme.
    Theme(ThemeColour),
    /// tmux's `-1`, shown as `none`: what an empty colour option such as
    /// `cursor-colour ""` gives. Unlike [`Default`](Colour::Default) it replaces
    /// the colour it is applied over; a terminal draws it as its default colour.
    Unset,
}

/// Client colour resolution and terminal depth sampled before formatting an SGR.
/// `None` uses the theme's basic ANSI fallback; an unopened or absent terminal
/// supplies both capabilities as true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourEscapeFacts {
    /// Client-resolved theme slot, or `None` to use the slot's basic ANSI fallback.
    pub theme_colour: Option<Colour>,
    /// Whether the destination terminal accepts 24-bit RGB SGR sequences.
    pub rgb: bool,
    /// Whether the destination terminal accepts indexed 256-colour SGR sequences.
    pub colours_256: bool,
}

/// The pure X11 scan result and the exact input suffix used by entry-point logging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X11Parse<'a> {
    /// Input slice to log, retaining trailing spaces but skipping leading spaces for named colours.
    pub logged: &'a [u8],
    /// Parsed RGB colour, or `None` when neither a numeric form nor an X11 name matched.
    pub colour: Option<Colour>,
}

// Flag bits of the C integer encoding; only the conversions below know them.
const ENCODED_PALETTE: i32 = 0x1000000;
const ENCODED_RGB: i32 = 0x2000000;
const ENCODED_THEME: i32 = 0x4000000;
const ENCODED_DEFAULT: i32 = 8;
const ENCODED_TERMINAL: i32 = 9;
const ENCODED_BRIGHT_BASE: i32 = 90;
// Options and formats (including pane_fg) expose tmux's -1 encoding for Unset.
const ENCODED_UNSET: i32 = -1;

impl From<Colour> for i32 {
    /// Encodes the value for tmux-compatible option and format numbers.
    /// Every variant has one canonical encoding, with `Unset` remaining `-1`.
    fn from(colour: Colour) -> i32 {
        match colour {
            Colour::Basic(ansi) => i32::from(ansi.index()),
            Colour::Default => ENCODED_DEFAULT,
            Colour::Terminal => ENCODED_TERMINAL,
            Colour::Bright(ansi) => ENCODED_BRIGHT_BASE + i32::from(ansi.index()),
            Colour::Palette(index) => ENCODED_PALETTE | i32::from(index),
            Colour::Rgb(red, green, blue) => {
                ENCODED_RGB | i32::from(red) << 16 | i32::from(green) << 8 | i32::from(blue)
            }
            Colour::Theme(theme) => ENCODED_THEME | theme.index() as i32,
            Colour::Unset => ENCODED_UNSET,
        }
    }
}

impl TryFrom<i32> for Colour {
    type Error = InvalidColour;

    /// Accepts exactly the integers `From<Colour>` produces.
    /// Rejects unknown flags, excess payload bits and out-of-range ANSI/theme slots.
    fn try_from(encoded: i32) -> Result<Self, InvalidColour> {
        let low_byte = (encoded & 0xff) as u8;
        match encoded {
            0..=7 => AnsiColour::try_from(low_byte).map(Colour::Basic),
            ENCODED_DEFAULT => Ok(Colour::Default),
            ENCODED_TERMINAL => Ok(Colour::Terminal),
            ENCODED_UNSET => Ok(Colour::Unset),
            90..=97 => AnsiColour::try_from(low_byte - 90).map(Colour::Bright),
            _ if encoded & !0xff == ENCODED_PALETTE => Ok(Colour::Palette(low_byte)),
            _ if encoded & !0xffffff == ENCODED_RGB => {
                Ok(Colour::Rgb((encoded >> 16) as u8, (encoded >> 8) as u8, low_byte))
            }
            _ if encoded & !0xff == ENCODED_THEME => ThemeColour::try_from(low_byte).map(Colour::Theme),
            _ => Err(InvalidColour),
        }
    }
}

/// The canonical name: `red`, `brightred`, `colour123`, `#rrggbb`, `themered`,
/// `default` or `terminal`, which `colour_fromstring` accepts back,
/// or `none` for [`Unset`](Colour::Unset), which it does not.
impl fmt::Display for Colour {
    /// Writes the canonical tmux name, RGB hex triplet or palette index.
    /// Port of `colour_tostring()` without static scratch storage; propagates writer errors.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Colour::Basic(ansi) => f.write_str(ansi.name()),
            Colour::Default => f.write_str("default"),
            Colour::Terminal => f.write_str("terminal"),
            Colour::Bright(ansi) => write!(f, "bright{}", ansi.name()),
            Colour::Palette(index) => write!(f, "colour{index}"),
            Colour::Rgb(red, green, blue) => write!(f, "#{red:02x}{green:02x}{blue:02x}"),
            Colour::Theme(theme) => f.write_str(
                theme
                    .entry()
                    .name,
            ),
            Colour::Unset => f.write_str("none"),
        }
    }
}

/// Parses a colour name as `set-option` and styles take it (`colour_fromstring`).
impl TryFrom<&[u8]> for Colour {
    type Error = InvalidColour;

    /// Port of `colour_fromstring()`: numeric payloads precede fixed names and
    /// X11 names. A `colour`/`color` prefix commits to a bounded palette index;
    /// malformed payloads, unknown names and `none` return `InvalidColour`.
    fn try_from(name: &[u8]) -> Result<Self, InvalidColour> {
        // Step 1: forms with a numeric payload.
        if let Some(hex) = name.strip_prefix(b"#")
            && hex.len() == 6
            && hex
                .iter()
                .all(u8::is_ascii_hexdigit)
        {
            let component = |at: usize| {
                let digits = str::from_utf8(&hex[at..at + 2]).map_err(|_| InvalidColour)?;
                u8::from_str_radix(digits, 16).map_err(|_| InvalidColour)
            };
            return Ok(Colour::Rgb(component(0)?, component(2)?, component(4)?));
        }
        // "colour" is tried before "color", and either prefix commits to a number.
        for prefix in [&b"colour"[..], b"color"] {
            if name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix) {
                let index = strtonum::strtonum(&name[prefix.len()..], 0, 255).map_err(|_| InvalidColour)?;
                return Ok(Colour::Palette(index as u8));
            }
        }

        // Step 2: fixed names; the basic and bright ones also by their SGR number.
        if name.eq_ignore_ascii_case(b"default") {
            return Ok(Colour::Default);
        }
        if name.eq_ignore_ascii_case(b"terminal") {
            return Ok(Colour::Terminal);
        }
        if let Some(theme) = ThemeColour::ALL
            .into_iter()
            .find(|theme| {
                name.eq_ignore_ascii_case(
                    theme
                        .entry()
                        .name
                        .as_bytes(),
                )
            })
        {
            return Ok(Colour::Theme(theme));
        }
        for ansi in AnsiColour::ALL {
            let basic = Colour::Basic(ansi);
            let bright = Colour::Bright(ansi);
            for colour in [basic, bright] {
                if name.eq_ignore_ascii_case(
                    colour
                        .to_string()
                        .as_bytes(),
                ) || name
                    == i32::from(colour)
                        .to_string()
                        .as_bytes()
                {
                    return Ok(colour);
                }
            }
        }

        // Step 3: the X11 colour database.
        Colour::from_x11_name(name).ok_or(InvalidColour)
    }
}

impl Colour {
    /// Parses option text into the encoded number stored by an option tree.
    pub fn parse_option(text: &[u8]) -> Result<i64, InvalidColour> {
        Self::try_from(text).map(|colour| i64::from(i32::from(colour)))
    }

    /// Looks up an X11 colour name, ignoring ASCII case (`colour_byname`).
    /// `grey`/`gray` followed by a percentage 0-100 gives that level of grey.
    /// Returns `None` for unknown names or invalid percentages; does not trim spaces.
    #[must_use]
    pub fn from_x11_name(name: &[u8]) -> Option<Colour> {
        if name.len() >= 4
            && (name[..4].eq_ignore_ascii_case(b"grey") || name[..4].eq_ignore_ascii_case(b"gray"))
        {
            if name.len() == 4 {
                return Some(Colour::Rgb(0xbe, 0xbe, 0xbe));
            }
            let percent = strtonum::strtonum(&name[4..], 0, 100).ok()?;
            // f64::round matches C round: halves round away from zero.
            let level = (2.55f64 * percent as f64).round() as u8;
            return Some(Colour::Rgb(level, level, level));
        }
        let &(_, packed) = X11_COLOURS
            .iter()
            .find(|(entry_name, _)| {
                entry_name
                    .as_bytes()
                    .eq_ignore_ascii_case(name)
            })?;
        let (red, green, blue) = unpack_rgb(packed);
        Some(Colour::Rgb(red, green, blue))
    }

    /// `Default` or `Terminal` (tmux `COLOUR_DEFAULT`): once a cell reaches the
    /// outer terminal, both mean "the terminal's own default colour".
    #[inline]
    #[must_use]
    pub const fn is_default_or_terminal(self) -> bool {
        matches!(self, Colour::Default | Colour::Terminal)
    }

    /// The fixed RGB value of this colour, or `None` for the default, terminal,
    /// theme and unset colours, which only the terminal or client can resolve.
    /// Port of `colour_force_rgb()` using the fixed xterm palette for indexed colours.
    #[must_use]
    pub fn to_rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Colour::Rgb(red, green, blue) => Some((red, green, blue)),
            Colour::Palette(index) => Some(palette_rgb(index)),
            Colour::Basic(ansi) => Some(palette_rgb(ansi.index())),
            Colour::Bright(ansi) => Some(palette_rgb(8 + ansi.index())),
            Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => None,
        }
    }

    /// This colour darkened by `percent` (`colour_dim`); colours without a fixed
    /// RGB value are returned unchanged.
    #[must_use]
    pub fn dimmed(self, percent: u32) -> Colour {
        if percent == 0 {
            return self;
        }
        let Some((red, green, blue)) = self.to_rgb() else {
            return self;
        };
        if percent >= 100 {
            return Colour::Rgb(0, 0, 0);
        }
        let dim = |component: u8| (u32::from(component) * (100 - percent) / 100) as u8;
        Colour::Rgb(dim(red), dim(green), dim(blue))
    }
    /// The foreground or background SGR sequence, downgraded to the sampled colour depth.
    /// Theme colours use the sampled palette entry, or their basic ANSI fallback.
    /// Returns `None` when the downgraded colour has no plain SGR form.
    /// Port of `colour_toescape()` without reading client state or emitting terminal output.
    pub fn to_escape(self, facts: ColourEscapeFacts, background: bool) -> Option<String> {
        let base: u32 = if background { 40 } else { 30 };

        // Step 1: resolve a theme colour. tmux's -1 carries the theme flag with an
        // index past the theme table, which resolves to the default colour.
        let colour = match (self, facts.theme_colour) {
            (Colour::Theme(_), Some(colour)) => colour,
            (Colour::Theme(theme), None) => Colour::Basic(theme.terminal_colour()),
            (Colour::Unset, _) => Colour::Default,
            (other, _) => other,
        };
        if matches!(colour, Colour::Default | Colour::Terminal) {
            return Some(format!("\x1b[{}m", base + 9));
        }

        // Step 2: downgrade to the terminal's colour depth.
        let mut colour = colour;
        if !facts.rgb
            && let Colour::Rgb(red, green, blue) = colour
        {
            colour = Colour::Palette(nearest_palette_index(red, green, blue));
        }
        if !facts.colours_256
            && let Colour::Palette(index) = colour
        {
            // As in tmux, only the eight normal colours of the 16-colour result
            // have an escape here; the bright half gets none.
            let sixteen = palette_to_sixteen(index);
            return (sixteen < 8).then(|| format!("\x1b[{}m", base + u32::from(sixteen)));
        }

        // Step 3: format.
        match colour {
            Colour::Rgb(red, green, blue) => Some(format!("\x1b[{};2;{red};{green};{blue}m", base + 8)),
            Colour::Palette(index) => Some(format!("\x1b[{};5;{index}m", base + 8)),
            Colour::Basic(ansi) => Some(format!("\x1b[{}m", base + u32::from(ansi.index()))),
            Colour::Bright(ansi) => Some(format!("\x1b[{}m", base + 60 + u32::from(ansi.index()))),
            Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => None,
        }
    }
    /// Whether this colour as a background means a light or dark theme
    /// (`colour_totheme`); unknown for colours without a fixed value.
    #[must_use]
    pub fn background_theme(self) -> ClientTheme {
        match self {
            Colour::Basic(AnsiColour::Black) | Colour::Bright(AnsiColour::Black) => ClientTheme::THEME_DARK,
            Colour::Basic(AnsiColour::White) | Colour::Bright(AnsiColour::White) => ClientTheme::THEME_LIGHT,
            _ => match self.to_rgb() {
                Some((red, green, blue)) if u32::from(red) + u32::from(green) + u32::from(blue) > 382 => {
                    ClientTheme::THEME_LIGHT
                }
                Some(_) => ClientTheme::THEME_DARK,
                None => ClientTheme::THEME_UNKNOWN,
            },
        }
    }
}

/// Scans the numeric forms of `colour_parseX11` before names, preserving the
/// surrounding-space and suffix rules. Logging belongs to the emulator's `x11_colour` entry point.
pub fn parse_x11(spec: &[u8]) -> X11Parse<'_> {
    let (logged, colour) = match parse_x11_numeric(spec) {
        Some(colour) => (spec, Some(colour)),
        None => {
            // Names trim both ends for lookup but keep trailing spaces in the log.
            let start = spec
                .iter()
                .position(|&byte| byte != b' ')
                .unwrap_or(spec.len());
            let end = spec
                .iter()
                .rposition(|&byte| byte != b' ')
                .map_or(start, |last| last + 1);
            (&spec[start..], Colour::from_x11_name(&spec[start..end]))
        }
    };
    X11Parse {
        logged,
        colour,
    }
}

/// The numeric forms of `colour_parseX11`, tried in its order with its
/// `sscanf` patterns. Returns `None` when no form converts or an ink fraction
/// falls outside 0..=1; trailing bytes are accepted where the pattern allows.
fn parse_x11_numeric(spec: &[u8]) -> Option<Colour> {
    // Step 1: 8-bit components. The exact lengths are tmux's; they keep the
    // two-digit patterns off the four-digit forms.
    if let Some([red, green, blue]) = scan_components(spec, b"rgb:", b"/", |cursor| cursor.hex(2))
        && spec.len() == 12
    {
        return Some(Colour::Rgb(red as u8, green as u8, blue as u8));
    }
    if let Some([red, green, blue]) = scan_components(spec, b"#", b"", |cursor| cursor.hex(2))
        && spec.len() == 7
    {
        return Some(Colour::Rgb(red as u8, green as u8, blue as u8));
    }
    if let Some([red, green, blue]) = scan_components(spec, b"", b",", SscanfCursor::decimal) {
        return Some(Colour::Rgb(red as u8, green as u8, blue as u8));
    }

    // Step 2: 16-bit components, of which the high byte is kept.
    if let Some([red, green, blue]) = scan_components(spec, b"rgb:", b"/", |cursor| cursor.hex(4))
        && spec.len() == 18
    {
        return Some(Colour::Rgb((red >> 8) as u8, (green >> 8) as u8, (blue >> 8) as u8));
    }
    if let Some([red, green, blue]) = scan_components(spec, b"#", b"", |cursor| cursor.hex(4))
        && spec.len() == 13
    {
        return Some(Colour::Rgb((red >> 8) as u8, (green >> 8) as u8, (blue >> 8) as u8));
    }

    // Step 3: ink fractions, each within 0..=1; CMY has no black ink.
    let inks = if let Some(inks) = scan_components(spec, b"cmyk:", b"/", SscanfCursor::double) {
        inks
    } else if let Some([cyan, magenta, yellow]) = scan_components(spec, b"cmy:", b"/", SscanfCursor::double) {
        [cyan, magenta, yellow, 0.0]
    } else {
        return None;
    };
    if !inks
        .iter()
        .all(|ink| (0.0..=1.0).contains(ink))
    {
        return None;
    }
    let [cyan, magenta, yellow, black] = inks;
    let level = |ink: f64| ((1.0 - ink) * (1.0 - black) * 255.0) as u8;
    Some(Colour::Rgb(level(cyan), level(magenta), level(yellow)))
}

/// Scans `prefix` and then `N` components separated by `separator`, the shape
/// of every numeric pattern in `colour_parseX11`. Like the `sscanf` result
/// tmux compared with `N`, it succeeds only if every component converts.
fn scan_components<'a, T: Copy + Default, const N: usize>(
    spec: &'a [u8],
    prefix: &[u8],
    separator: &[u8],
    component: impl Fn(&mut SscanfCursor<'a>) -> Option<T>,
) -> Option<[T; N]> {
    let mut cursor = SscanfCursor {
        rest: spec,
    };
    cursor.literal(prefix)?;
    let mut components = [T::default(); N];
    for (index, slot) in components
        .iter_mut()
        .enumerate()
    {
        if index > 0 {
            cursor.literal(separator)?;
        }
        *slot = component(&mut cursor)?;
    }
    Some(components)
}

/// Borrows the unconsumed suffix of one numeric X11 specification.
/// Reads the conversions glibc `sscanf` used in tmux's `colour_parseX11`,
/// preserving signs, field widths, whitespace and trailing-byte acceptance.
/// A failed conversion may consume a prefix; each pattern starts a fresh cursor.
struct SscanfCursor<'a> {
    rest: &'a [u8],
}

fn is_sign(byte: &u8) -> bool {
    matches!(byte, b'+' | b'-')
}

fn hex_digit(byte: u8) -> Option<u32> {
    char::from(byte).to_digit(16)
}

impl<'a> SscanfCursor<'a> {
    /// Consumes the next byte if `accept` allows it; otherwise returns `None`
    /// without advancing, including at the end of the specification.
    fn take(&mut self, accept: impl Fn(&u8) -> bool) -> Option<u8> {
        let (&byte, rest) = self
            .rest
            .split_first()?;
        if !accept(&byte) {
            return None;
        }
        self.rest = rest;
        Some(byte)
    }

    /// Consumes the longest run of bytes `accept` allows, borrowing that run
    /// from the original specification; an empty run leaves the cursor unchanged.
    fn take_while(&mut self, accept: impl Fn(&u8) -> bool) -> &'a [u8] {
        let length = self
            .rest
            .iter()
            .take_while(|&byte| accept(byte))
            .count();
        let (taken, rest) = self
            .rest
            .split_at(length);
        self.rest = rest;
        taken
    }

    /// Consumes format text between conversions, matching byte for byte.
    /// A mismatch returns `None` and leaves the cursor unchanged.
    fn literal(&mut self, text: &[u8]) -> Option<()> {
        self.rest = self
            .rest
            .strip_prefix(text)?;
        Some(())
    }

    /// Numeric conversions start by skipping white space, which no field width counts.
    fn skip_space(&mut self) {
        self.take_while(|&byte| is_c_space(byte));
    }

    /// `%0<width>x` into an `unsigned int`, with a field width of 2 or 4.
    /// A sign and a `0x` prefix count toward `width` but are not digits, so a
    /// field of only those fails; `-` negates the value as `strtoul` does.
    /// Advances through the scanned prefix, even when there are no digits.
    fn hex(&mut self, width: usize) -> Option<u32> {
        self.skip_space();
        let mut remaining = width;
        let sign = self.take(is_sign);
        if sign.is_some() {
            remaining -= 1;
        }
        let mut digits = 0;
        if remaining != 0
            && self
                .take(|&byte| byte == b'0')
                .is_some()
        {
            remaining -= 1;
            if remaining != 0
                && self
                    .take(|byte| byte.eq_ignore_ascii_case(&b'x'))
                    .is_some()
            {
                remaining -= 1;
            } else {
                digits = 1;
            }
        }
        let mut value = 0u32;
        while remaining != 0
            && let Some(digit) = self
                .take(u8::is_ascii_hexdigit)
                .and_then(hex_digit)
        {
            value = value << 4 | digit;
            digits += 1;
            remaining -= 1;
        }
        if digits == 0 {
            return None;
        }
        Some(if sign == Some(b'-') {
            // Wraps like C: strtoul negates an unsigned value.
            value.wrapping_neg()
        } else {
            value
        })
    }

    /// `%d` into an `unsigned int`: `strtol` saturates at the `long` range and
    /// the `int` store keeps the low 32 bits. Consumes whitespace, sign and
    /// digits; returns `None` if no digit follows the optional sign.
    fn decimal(&mut self) -> Option<u32> {
        self.skip_space();
        let negative = self.take(is_sign) == Some(b'-');
        let digits = self.take_while(u8::is_ascii_digit);
        if digits.is_empty() {
            return None;
        }
        let magnitude = digits
            .iter()
            .try_fold(0u64, |value, &digit| {
                value
                    .checked_mul(10)?
                    .checked_add(u64::from(digit - b'0'))
            });
        let long = match (negative, magnitude) {
            (false, Some(magnitude)) => i64::try_from(magnitude).unwrap_or(i64::MAX),
            (true, Some(magnitude)) => 0i64
                .checked_sub_unsigned(magnitude)
                .unwrap_or(i64::MIN),
            (false, None) => i64::MAX,
            (true, None) => i64::MIN,
        };
        Some(long as u32)
    }

    /// `%lf`, except that the `nan` and `inf` spellings fail: every caller
    /// wants a value within 0..=1 and rejects those anyway. Consumes a decimal
    /// or hexadecimal prefix; missing digits or an incomplete exponent fail.
    fn double(&mut self) -> Option<f64> {
        self.skip_space();
        let negative = self.take(is_sign) == Some(b'-');
        let hexadecimal = self
            .rest
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"0x"));
        if hexadecimal {
            self.rest = &self.rest[2..];
        }

        // glibc's scan: digits, one point, then an exponent marker that needs
        // digits of its own and allows a sign right after it but no point.
        let body_start = self.rest;
        let exponent_marker = if hexadecimal { b'p' } else { b'e' };
        let (mut seen_digit, mut seen_point, mut seen_exponent) = (false, false, false);
        let mut previous = None;
        while let Some(&byte) = self
            .rest
            .first()
        {
            let lower = byte.to_ascii_lowercase();
            if byte.is_ascii_digit() || (hexadecimal && !seen_exponent && byte.is_ascii_hexdigit()) {
                seen_digit = true;
            } else if previous == Some(exponent_marker) && is_sign(&byte) {
                // The exponent's sign.
            } else if seen_digit && !seen_exponent && lower == exponent_marker {
                (seen_digit, seen_point, seen_exponent) = (false, true, true);
            } else if !seen_point && byte == b'.' {
                seen_point = true;
            } else {
                break;
            }
            previous = Some(lower);
            self.rest = &self.rest[1..];
        }
        if !seen_digit {
            return None;
        }

        let body = &body_start[..body_start.len()
            - self
                .rest
                .len()];
        let magnitude = if hexadecimal {
            hex_float_magnitude(body)
        } else {
            // What was scanned is also a valid Rust float literal.
            str::from_utf8(body)
                .ok()?
                .parse::<f64>()
                .ok()?
        };
        Some(if negative { -magnitude } else { magnitude })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AnsiColour, ClientTheme, Colour, ColourEscapeFacts, InvalidColour, ThemeColour, X11_COLOURS, parse_x11,
        unpack_rgb,
    };
    use crate::test_fixtures::sample_colours;

    fn parse(name: &str) -> Result<Colour, InvalidColour> {
        Colour::try_from(name.as_bytes())
    }

    #[test]
    fn looks_up_every_x11_name() {
        for &(name, packed) in X11_COLOURS {
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("grey") || lower.starts_with("gray") {
                // Shadowed by the percentage form, as in tmux.
                continue;
            }
            let (red, green, blue) = unpack_rgb(packed);
            let expected = Colour::Rgb(red, green, blue);
            assert_eq!(Colour::from_x11_name(name.as_bytes()), Some(expected), "{name:?}");
            let upper = name.to_ascii_uppercase();
            assert_eq!(Colour::from_x11_name(upper.as_bytes()), Some(expected));
            assert_eq!(parse(&expected.to_string()), Ok(expected));
        }
    }

    #[test]
    fn falls_back_to_x11_names_after_the_tmux_ones() {
        assert_eq!(parse("DarkRed"), Ok(Colour::Rgb(0x8b, 0, 0)));
        // "red" is also an X11 name, but the ANSI colour wins.
        assert_eq!(parse("red"), Ok(Colour::Basic(AnsiColour::Red)));
        assert_eq!(Colour::from_x11_name(b"red"), Some(Colour::Rgb(0xff, 0, 0)));
    }

    #[test]
    fn grey_takes_a_percentage() {
        assert_eq!(parse("grey"), Ok(Colour::Rgb(0xbe, 0xbe, 0xbe)));
        assert_eq!(parse("Gray0"), Ok(Colour::Rgb(0, 0, 0)));
        // 2.55 * 50 is just below 127.5 in binary floating point, as in C.
        assert_eq!(parse("grey50"), Ok(Colour::Rgb(127, 127, 127)));
        assert_eq!(parse("grey100"), Ok(Colour::Rgb(255, 255, 255)));
    }

    #[test]
    fn parses_x11_colour_specifications() {
        let parse_x11 = |spec: &str| parse_x11(spec.as_bytes()).colour;
        let pink = Some(Colour::Rgb(0xff, 0x00, 0x80));
        assert_eq!(parse_x11("rgb:ff/00/80"), pink);
        assert_eq!(parse_x11("#ff0080"), pink);
        assert_eq!(parse_x11("255,0,128"), pink);
        assert_eq!(parse_x11("rgb:ffff/0000/8080"), pink);
        assert_eq!(parse_x11("#ffff00008080"), pink);
        assert_eq!(parse_x11("cmyk:0/1/0.5/0"), Some(Colour::Rgb(255, 0, 127)));
        assert_eq!(parse_x11("  DarkRed  "), Some(Colour::Rgb(0x8b, 0, 0)));
        assert_eq!(parse_x11("cmy:2/0/0"), None);
        assert_eq!(parse_x11("nosuchcolour"), None);
    }

    #[test]
    fn x11_scan_keeps_the_logged_suffix() {
        for (spec, logged, colour) in [
            (b"  DarkRed  ".as_slice(), b"DarkRed  ".as_slice(), Some(Colour::Rgb(0x8b, 0, 0))),
            (b"  nosuchcolour  ", b"nosuchcolour  ", None),
            (b"  1,2,3junk", b"  1,2,3junk", Some(Colour::Rgb(1, 2, 3))),
            (b"   ", b"", None),
            (b"\tred", b"\tred", None),
        ] {
            let parsed = parse_x11(spec);
            assert_eq!(parsed.logged, logged);
            assert_eq!(parsed.colour, colour);
        }
    }

    type X11Case = (&'static str, Option<(u8, u8, u8)>);

    /// Odd forms whose results tmux got from glibc `sscanf`, checked
    /// against it when the byte parser replaced it.
    const SSCANF_QUIRKS: &[X11Case] = &[
        // Hex fields: width counts sign and prefix; a sign negates.
        ("rgb:f/ff/fff", Some((0x0f, 0xff, 0xff))),
        ("rgb:-1/+f/00", Some((0xff, 0x0f, 0x00))),
        ("rgb:-1/+f/0x", None),
        ("rgb: f/ f/ f", Some((0x0f, 0x0f, 0x0f))),
        ("rgb:-fff/+fff/0xff", Some((0xf0, 0x0f, 0x00))),
        ("#fff000888", None),
        // Decimal fields: white space before a number, long saturation, low byte kept.
        (" 1, 2, 3", Some((1, 2, 3))),
        ("1 ,2,3", None),
        ("-1,256,1000", Some((0xff, 0x00, 0xe8))),
        ("1,2,3junk", Some((1, 2, 3))),
        ("99999999999999999999,0,0", Some((0xff, 0, 0))),
        ("-99999999999999999999,0,0", Some((0, 0, 0))),
        ("0x10,0,0", None),
        // Fractions: hexadecimal floats, signed zero, rounding near zero.
        ("cmyk:0x.8/0/0/0", Some((127, 255, 255))),
        ("cmyk:1e/0/0/0", None),
        ("cmy:1e-1/.5/1./", Some((229, 127, 0))),
        ("cmy:1e-1/.5/1.", Some((229, 127, 0))),
        ("cmy:-0/0/0", Some((255, 255, 255))),
        ("cmy:-0x1p-1075/0/0", Some((255, 255, 255))),
        ("cmy:-0x1.0000001p-1075/0/0", None),
        ("cmy:1e-400/0/0", Some((255, 255, 255))),
        ("cmy:nan/0/0", None),
        ("cmy:inf/0/0", None),
        ("cmy:0.5 /0/0", None),
        // Names: only spaces are trimmed.
        ("  gray100 ", Some((255, 255, 255))),
        ("\tred", None),
        ("rgbi:0.5/0.5/0.5", None),
    ];

    #[test]
    fn keeps_the_sscanf_quirks() {
        for &(spec, expected) in SSCANF_QUIRKS {
            let expected = expected.map(|(red, green, blue)| Colour::Rgb(red, green, blue));
            assert_eq!(parse_x11(spec.as_bytes()).colour, expected, "{spec:?}");
        }
    }

    #[test]
    fn numeric_patterns_keep_their_lengths_and_suffix_rules() {
        for (spec, expected) in [
            ("rgb:12/34/56", Some(Colour::Rgb(0x12, 0x34, 0x56))),
            ("rgb:12/34/56x", None),
            ("#123456x", None),
            ("rgb:1234/5678/9abc", Some(Colour::Rgb(0x12, 0x56, 0x9a))),
            ("#123456789abc", Some(Colour::Rgb(0x12, 0x56, 0x9a))),
            ("1,2,3x", Some(Colour::Rgb(1, 2, 3))),
            ("cmyk:0/0/0/1x", Some(Colour::Rgb(0, 0, 0))),
            ("cmyk:0/0/0/2", None),
            ("cmy:0/0/0junk", Some(Colour::Rgb(255, 255, 255))),
        ] {
            assert_eq!(parse_x11(spec.as_bytes()).colour, expected, "{spec:?}");
        }
    }

    mod encoding {
        use super::{AnsiColour, Colour, InvalidColour, ThemeColour, sample_colours};

        /// Given an unset colour, when crossing the numeric option/format boundary, then tmux's -1 remains distinct.
        #[test]
        fn unset_keeps_its_user_visible_number_and_name() {
            // Given / When / Then
            assert_eq!(i32::from(Colour::Unset), -1, "unset format number");
            assert_eq!(Colour::try_from(-1), Ok(Colour::Unset), "unset option number");
            assert_eq!(Colour::Unset.to_string(), "none", "unset display name");
            assert_eq!(Colour::Unset.to_rgb(), None, "unset has no RGB value");
        }

        /// Given colour option text, when parsed, then invalid and unset names fail rather than storing -1.
        #[test]
        fn option_text_rejects_unset_and_invalid_names() {
            // Given / When / Then
            for text in [b"none".as_slice(), b"-1", b"", b"not-a-colour"] {
                assert_eq!(Colour::parse_option(text), Err(InvalidColour), "{text:?}");
            }
            assert_eq!(Colour::parse_option(b"red"), Ok(1), "basic colour option");
            assert_eq!(Colour::parse_option(b"#123456"), Ok(0x2123456), "RGB colour option");
        }

        #[test]
        fn matches_the_c_integers() {
            assert_eq!(i32::from(Colour::Basic(AnsiColour::Black)), 0);
            assert_eq!(i32::from(Colour::Basic(AnsiColour::White)), 7);
            assert_eq!(i32::from(Colour::Default), 8);
            assert_eq!(i32::from(Colour::Terminal), 9);
            assert_eq!(i32::from(Colour::Bright(AnsiColour::Black)), 90);
            assert_eq!(i32::from(Colour::Bright(AnsiColour::White)), 97);
            assert_eq!(i32::from(Colour::Palette(0)), 0x1000000);
            assert_eq!(i32::from(Colour::Palette(255)), 0x10000ff);
            assert_eq!(i32::from(Colour::Rgb(0x12, 0x34, 0x56)), 0x2123456);
            assert_eq!(i32::from(Colour::Theme(ThemeColour::Black)), 0x4000000);
            assert_eq!(i32::from(Colour::Theme(ThemeColour::Magenta)), 0x4000009);
            assert_eq!(i32::from(Colour::Unset), -1);
        }

        #[test]
        fn round_trips_every_colour() {
            for colour in sample_colours()
                .into_iter()
                .chain([Colour::Unset])
            {
                assert_eq!(Colour::try_from(i32::from(colour)), Ok(colour), "{colour:?}");
            }
        }

        #[test]
        fn round_trips_every_encoded_integer() {
            let mut encoded: Vec<i32> = (-1..=7)
                .chain(8..=9)
                .chain(90..=97)
                .collect();
            encoded.extend((0..=255).map(|index| 0x1000000 | index));
            encoded.extend((0..10).map(|index| 0x4000000 | index));
            encoded.extend([0x2000000, 0x2ffffff, 0x2123456]);
            for value in encoded {
                let colour = Colour::try_from(value).expect("a colour encoding");
                assert_eq!(i32::from(colour), value);
            }
        }

        #[test]
        fn the_c_zero_encoding_is_black() {
            let colour = Colour::try_from(0).unwrap();
            assert_eq!(colour, Colour::Basic(AnsiColour::Black));
            assert_eq!(i32::from(colour), 0);
        }

        #[test]
        fn rejects_integers_that_encode_no_colour() {
            for value in [-2, 10, 89, 98, 0x1000100, 0x400000a, 0x3000000, 0x8000000] {
                assert_eq!(Colour::try_from(value), Err(InvalidColour), "{value:#x}");
            }
        }
    }

    mod names {
        use super::{AnsiColour, Colour, InvalidColour, ThemeColour, parse, sample_colours};

        #[test]
        fn display_parses_back_to_the_same_colour() {
            for colour in sample_colours() {
                assert_eq!(parse(&colour.to_string()), Ok(colour));
            }
        }

        #[test]
        fn display_matches_tmux_names() {
            let expected = [
                (Colour::Basic(AnsiColour::Red), "red"),
                (Colour::Bright(AnsiColour::Magenta), "brightmagenta"),
                (Colour::Default, "default"),
                (Colour::Terminal, "terminal"),
                (Colour::Palette(7), "colour7"),
                (Colour::Rgb(0x0a, 0xb0, 0xff), "#0ab0ff"),
                (Colour::Theme(ThemeColour::LightGrey), "themelightgrey"),
                (Colour::Unset, "none"),
            ];
            for (colour, name) in expected {
                assert_eq!(colour.to_string(), name);
            }
        }

        #[test]
        fn accepts_the_alternative_spellings() {
            assert_eq!(parse("RED"), Ok(Colour::Basic(AnsiColour::Red)));
            assert_eq!(parse("1"), Ok(Colour::Basic(AnsiColour::Red)));
            assert_eq!(parse("91"), Ok(Colour::Bright(AnsiColour::Red)));
            assert_eq!(parse("Default"), Ok(Colour::Default));
            assert_eq!(parse("ThemeCyan"), Ok(Colour::Theme(ThemeColour::Cyan)));
            assert_eq!(parse("#ABCDEF"), Ok(Colour::Rgb(0xab, 0xcd, 0xef)));
            for index in 0..=255 {
                assert_eq!(parse(&format!("color{index}")), Ok(Colour::Palette(index)));
                assert_eq!(parse(&format!("COLOUR{index}")), Ok(Colour::Palette(index)));
            }
            // strtonum rules: surrounding space before the digits and a sign are accepted.
            assert_eq!(parse("colour +5"), Ok(Colour::Palette(5)));
        }

        #[test]
        fn rejects_malformed_names() {
            for name in [
                "",
                "8",
                "9",
                "none",
                "#12345",
                "#1234567",
                "#12345g",
                "colour256",
                "colour-1",
                "colourx",
                "colour",
                "color",
                "colorful",
                "grey101",
                "greyx",
                "nosuchcolour",
            ] {
                assert_eq!(parse(name), Err(InvalidColour), "{name:?}");
            }
        }
    }

    mod conversions {
        use super::{AnsiColour, ClientTheme, Colour, ColourEscapeFacts, ThemeColour};

        #[test]
        fn fixed_colours_have_rgb_values() {
            assert_eq!(Colour::Basic(AnsiColour::Red).to_rgb(), Some((0x80, 0, 0)));
            assert_eq!(Colour::Bright(AnsiColour::Red).to_rgb(), Some((0xff, 0, 0)));
            assert_eq!(Colour::Palette(16).to_rgb(), Some((0, 0, 0)));
            assert_eq!(Colour::Palette(255).to_rgb(), Some((0xee, 0xee, 0xee)));
            assert_eq!(Colour::Rgb(1, 2, 3).to_rgb(), Some((1, 2, 3)));
            for colour in [Colour::Default, Colour::Terminal, Colour::Theme(ThemeColour::Red), Colour::Unset] {
                assert_eq!(colour.to_rgb(), None);
            }
        }

        #[test]
        fn dims_only_fixed_colours() {
            let colour = Colour::Rgb(200, 100, 50);
            assert_eq!(colour.dimmed(0), colour);
            assert_eq!(colour.dimmed(50), Colour::Rgb(100, 50, 25));
            assert_eq!(colour.dimmed(100), Colour::Rgb(0, 0, 0));
            assert_eq!(Colour::Palette(9).dimmed(50), Colour::Rgb(0x7f, 0, 0));
            assert_eq!(Colour::Default.dimmed(50), Colour::Default);
            let theme = Colour::Theme(ThemeColour::Blue);
            assert_eq!(theme.dimmed(100), theme);
        }

        #[test]
        fn background_brightness_picks_the_theme() {
            let theme = Colour::background_theme;
            let (dark, light) = (ClientTheme::THEME_DARK, ClientTheme::THEME_LIGHT);
            assert_eq!(theme(Colour::Basic(AnsiColour::Black)), dark);
            assert_eq!(theme(Colour::Bright(AnsiColour::Black)), dark);
            assert_eq!(theme(Colour::Basic(AnsiColour::White)), light);
            assert_eq!(theme(Colour::Rgb(127, 127, 128)), dark);
            assert_eq!(theme(Colour::Rgb(128, 128, 128)), light);
            assert_eq!(theme(Colour::Palette(231)), light);
            assert_eq!(theme(Colour::Default), ClientTheme::THEME_UNKNOWN);
        }

        #[test]
        fn escapes_without_a_client() {
            let facts = ColourEscapeFacts {
                theme_colour: None,
                rgb: true,
                colours_256: true,
            };
            let escape = |colour: Colour, background| colour.to_escape(facts, background);
            let theme = Colour::Theme(ThemeColour::Green);
            assert_eq!(escape(theme, false).as_deref(), Some("\x1b[32m"));
            assert_eq!(escape(Colour::Default, true).as_deref(), Some("\x1b[49m"));
            assert_eq!(escape(Colour::Unset, false).as_deref(), Some("\x1b[39m"));
            assert_eq!(escape(Colour::Bright(AnsiColour::Red), true).as_deref(), Some("\x1b[101m"));
            assert_eq!(escape(Colour::Palette(200), false).as_deref(), Some("\x1b[38;5;200m"));
            let rgb = Colour::Rgb(1, 2, 3);
            assert_eq!(escape(rgb, true).as_deref(), Some("\x1b[48;2;1;2;3m"));
        }

        #[test]
        fn sampled_facts_preserve_theme_resolution_and_depth_downgrades() {
            let theme = Colour::Theme(ThemeColour::Green);
            for (colour, theme_colour, rgb, colours_256, expected) in [
                (theme, Some(Colour::Rgb(0, 0, 0)), true, true, Some("\x1b[38;2;0;0;0m")),
                (theme, Some(Colour::Rgb(0, 0, 0)), false, true, Some("\x1b[38;5;16m")),
                (theme, Some(Colour::Rgb(0, 0, 0)), false, false, Some("\x1b[30m")),
                (Colour::Palette(15), None, false, false, None),
                (theme, Some(Colour::Default), false, false, Some("\x1b[39m")),
                (theme, Some(Colour::Terminal), false, false, Some("\x1b[39m")),
                (theme, Some(Colour::Unset), true, true, None),
                (theme, Some(theme), true, true, None),
                (Colour::Unset, Some(Colour::Rgb(1, 2, 3)), false, false, Some("\x1b[39m")),
            ] {
                let facts = ColourEscapeFacts {
                    theme_colour,
                    rgb,
                    colours_256,
                };
                assert_eq!(
                    colour
                        .to_escape(facts, false)
                        .as_deref(),
                    expected,
                    "{colour:?} {facts:?}"
                );
            }
        }
    }
}
