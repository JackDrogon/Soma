pub use crate::app::server_client::{Client, ClientTheme};

use crate::app::core::CoreState;
use crate::config::options::OptionOwner;

use crate::app::log::LogBytes;
use crate::platform::compat::strtonum::strtonum;
use crate::platform::{hex_float_magnitude, is_c_space};
use crate::terminal::tty::TtyFlags;
use crate::terminal::tty_term::TermFlags;
use core::ffi::CStr;
use std::ffi::CString;
use std::fmt;

/// One of the eight standard ANSI colours, in SGR order (`30 + index`).
///
/// `repr(u8)` makes `Black` the all-zero value; see [`Colour`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AnsiColour {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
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

    #[inline]
    fn try_from(index: u8) -> Result<Self, InvalidColour> {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .ok_or(InvalidColour)
    }
}

/// A colour chosen by the client's light/dark theme rather than fixed in advance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeColour {
    Black,
    White,
    LightGrey,
    DarkGrey,
    Green,
    Yellow,
    Red,
    Blue,
    Cyan,
    Magenta,
}

/// What each theme colour is called and where its value comes from.
struct ThemeColourEntry {
    name: &'static str,
    dark_option: &'static CStr,
    light_option: &'static CStr,
    /// Used when themes are off or the value cannot be resolved.
    terminal_colour: AnsiColour,
}

/// Indexed by `ThemeColour as usize`.
const THEME_COLOUR_TABLE: [ThemeColourEntry; ThemeColour::COUNT] = [
    ThemeColourEntry {
        name: "themeblack",
        dark_option: c"dark-theme-black",
        light_option: c"light-theme-black",
        terminal_colour: AnsiColour::Black,
    },
    ThemeColourEntry {
        name: "themewhite",
        dark_option: c"dark-theme-white",
        light_option: c"light-theme-white",
        terminal_colour: AnsiColour::White,
    },
    ThemeColourEntry {
        name: "themelightgrey",
        dark_option: c"dark-theme-light-grey",
        light_option: c"light-theme-light-grey",
        terminal_colour: AnsiColour::White,
    },
    ThemeColourEntry {
        name: "themedarkgrey",
        dark_option: c"dark-theme-dark-grey",
        light_option: c"light-theme-dark-grey",
        terminal_colour: AnsiColour::Black,
    },
    ThemeColourEntry {
        name: "themegreen",
        dark_option: c"dark-theme-green",
        light_option: c"light-theme-green",
        terminal_colour: AnsiColour::Green,
    },
    ThemeColourEntry {
        name: "themeyellow",
        dark_option: c"dark-theme-yellow",
        light_option: c"light-theme-yellow",
        terminal_colour: AnsiColour::Yellow,
    },
    ThemeColourEntry {
        name: "themered",
        dark_option: c"dark-theme-red",
        light_option: c"light-theme-red",
        terminal_colour: AnsiColour::Red,
    },
    ThemeColourEntry {
        name: "themeblue",
        dark_option: c"dark-theme-blue",
        light_option: c"light-theme-blue",
        terminal_colour: AnsiColour::Blue,
    },
    ThemeColourEntry {
        name: "themecyan",
        dark_option: c"dark-theme-cyan",
        light_option: c"light-theme-cyan",
        terminal_colour: AnsiColour::Cyan,
    },
    ThemeColourEntry {
        name: "thememagenta",
        dark_option: c"dark-theme-magenta",
        light_option: c"light-theme-magenta",
        terminal_colour: AnsiColour::Magenta,
    },
];

impl ThemeColour {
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
    #[inline]
    #[must_use]
    pub fn option_name(self, theme: ClientTheme) -> &'static CStr {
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
/// Converts losslessly to and from the C integer encoding (`From<Colour> for i32`,
/// `TryFrom<i32>`) that fields not yet migrated still hold, including `-1`
/// ([`Unset`](Colour::Unset)).
///
/// `repr(u8)` fixes the layout so that all-zero memory is `Basic(Black)`, the C
/// encoding `0`: cells still live inside structs that C-style code allocates
/// zeroed (`xcalloc`, `MaybeUninit::zeroed`).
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

/// An integer, name or byte string that does not denote any colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidColour;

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

    fn try_from(name: &[u8]) -> Result<Self, InvalidColour> {
        // Step 1: forms with a numeric payload.
        if let Some(hex) = name.strip_prefix(b"#")
            && hex.len() == 6
            && hex
                .iter()
                .all(u8::is_ascii_hexdigit)
        {
            let component = |at: usize| {
                let digits = core::str::from_utf8(&hex[at..at + 2]).map_err(|_| InvalidColour)?;
                u8::from_str_radix(digits, 16).map_err(|_| InvalidColour)
            };
            return Ok(Colour::Rgb(component(0)?, component(2)?, component(4)?));
        }
        // "colour" is tried before "color", and either prefix commits to a number.
        for prefix in [&b"colour"[..], b"color"] {
            if name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix) {
                let index = strtonum(&name[prefix.len()..], 0, 255).map_err(|_| InvalidColour)?;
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
    pub(crate) fn parse_option(text: &[u8]) -> Result<i64, InvalidColour> {
        Self::try_from(text).map(|colour| i64::from(i32::from(colour)))
    }
}

/// The colour's [`Display`](fmt::Display) name for C-string consumers.
impl From<Colour> for CString {
    fn from(colour: Colour) -> CString {
        CString::new(colour.to_string()).expect("colour names have no NUL")
    }
}

/// Squared distance between two colours in RGB space.
fn distance_squared(first: (i32, i32, i32), second: (i32, i32, i32)) -> i32 {
    let (red, green, blue) = (first.0 - second.0, first.1 - second.1, first.2 - second.2);
    red * red + green * green + blue * blue
}

/// Which of the six levels of the 256-colour cube a component falls on.
fn cube_level(value: u8) -> usize {
    match value {
        0..48 => 0,
        48..114 => 1,
        _ => (usize::from(value) - 35) / 40,
    }
}

/// The 256-colour palette entry closest to an RGB colour: an exact cube
/// entry, else whichever of the nearest cube entry and grey ramp entry is closer.
#[must_use]
pub fn nearest_palette_index(red: u8, green: u8, blue: u8) -> u8 {
    const CUBE_VALUES: [i32; 6] = [0, 0x5f, 0x87, 0xaf, 0xd7, 0xff];

    let target = (i32::from(red), i32::from(green), i32::from(blue));
    let levels = (cube_level(red), cube_level(green), cube_level(blue));
    let cube_index = (16 + 36 * levels.0 + 6 * levels.1 + levels.2) as u8;
    let cube = (CUBE_VALUES[levels.0], CUBE_VALUES[levels.1], CUBE_VALUES[levels.2]);
    if cube == target {
        return cube_index;
    }

    let grey_average = (target.0 + target.1 + target.2) / 3;
    let grey_step = if grey_average > 238 {
        23
    } else {
        (grey_average - 3) / 10
    };
    let grey = 8 + 10 * grey_step;
    if distance_squared((grey, grey, grey), target) < distance_squared(cube, target) {
        (232 + grey_step) as u8
    } else {
        cube_index
    }
}

impl Colour {
    /// `Default` or `Terminal` (tmux `COLOUR_DEFAULT`): once a cell reaches the
    /// outer terminal, both mean "the terminal's own default colour".
    #[inline]
    #[must_use]
    pub const fn is_default_or_terminal(self) -> bool {
        matches!(self, Colour::Default | Colour::Terminal)
    }

    /// The fixed RGB value of this colour, or `None` for the default, terminal,
    /// theme and unset colours, which only the terminal or client can resolve.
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
    /// The foreground or background SGR sequence, downgraded to the client's colour depth.
    /// Theme colours use the client's palette, or their terminal colour without a client.
    /// Returns `None` when the downgraded colour has no plain SGR form.
    pub(crate) fn to_escape(self, client: Option<&Client>, background: bool) -> Option<String> {
        let base: u32 = if background { 40 } else { 30 };
        let mut term_flags = TermFlags::COLOURS_256 | TermFlags::RGB_COLOURS;
        if let Some(client) = client
            && client
                .tty()
                .flags()
                .contains(TtyFlags::OPENED)
            && client
                .tty()
                .has_term()
        {
            term_flags = client
                .tty()
                .term()
                .flags();
        }

        // Step 1: resolve a theme colour. tmux's -1 carries the theme flag with an
        // index past the theme table, which resolves to the default colour.
        let colour = match (self, client) {
            (Colour::Theme(theme), Some(client)) => client.theme_colours()[theme.index()],
            (Colour::Theme(theme), None) => Colour::Basic(theme.terminal_colour()),
            (Colour::Unset, _) => Colour::Default,
            (other, _) => other,
        };
        if matches!(colour, Colour::Default | Colour::Terminal) {
            return Some(format!("\x1b[{}m", base + 9));
        }

        // Step 2: downgrade to the terminal's colour depth.
        let mut colour = colour;
        if !term_flags.contains(TermFlags::RGB_COLOURS)
            && let Colour::Rgb(red, green, blue) = colour
        {
            colour = Colour::Palette(nearest_palette_index(red, green, blue));
        }
        if !term_flags.contains(TermFlags::COLOURS_256)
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
}

impl Colour {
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

/// Splits a `0xrrggbb` table value into its components.
fn unpack_rgb(packed: u32) -> (u8, u8, u8) {
    ((packed >> 16) as u8, (packed >> 8) as u8, packed as u8)
}

/// The RGB value of a 256-colour palette entry (`colour_256toRGB`).
fn palette_rgb(index: u8) -> (u8, u8, u8) {
    const TABLE: [u32; 256] = [
        0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0xff0000,
        0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff, 0x000000, 0x00005f, 0x000087, 0x0000af,
        0x0000d7, 0x0000ff, 0x005f00, 0x005f5f, 0x005f87, 0x005faf, 0x005fd7, 0x005fff, 0x008700, 0x00875f,
        0x008787, 0x0087af, 0x0087d7, 0x0087ff, 0x00af00, 0x00af5f, 0x00af87, 0x00afaf, 0x00afd7, 0x00afff,
        0x00d700, 0x00d75f, 0x00d787, 0x00d7af, 0x00d7d7, 0x00d7ff, 0x00ff00, 0x00ff5f, 0x00ff87, 0x00ffaf,
        0x00ffd7, 0x00ffff, 0x5f0000, 0x5f005f, 0x5f0087, 0x5f00af, 0x5f00d7, 0x5f00ff, 0x5f5f00, 0x5f5f5f,
        0x5f5f87, 0x5f5faf, 0x5f5fd7, 0x5f5fff, 0x5f8700, 0x5f875f, 0x5f8787, 0x5f87af, 0x5f87d7, 0x5f87ff,
        0x5faf00, 0x5faf5f, 0x5faf87, 0x5fafaf, 0x5fafd7, 0x5fafff, 0x5fd700, 0x5fd75f, 0x5fd787, 0x5fd7af,
        0x5fd7d7, 0x5fd7ff, 0x5fff00, 0x5fff5f, 0x5fff87, 0x5fffaf, 0x5fffd7, 0x5fffff, 0x870000, 0x87005f,
        0x870087, 0x8700af, 0x8700d7, 0x8700ff, 0x875f00, 0x875f5f, 0x875f87, 0x875faf, 0x875fd7, 0x875fff,
        0x878700, 0x87875f, 0x878787, 0x8787af, 0x8787d7, 0x8787ff, 0x87af00, 0x87af5f, 0x87af87, 0x87afaf,
        0x87afd7, 0x87afff, 0x87d700, 0x87d75f, 0x87d787, 0x87d7af, 0x87d7d7, 0x87d7ff, 0x87ff00, 0x87ff5f,
        0x87ff87, 0x87ffaf, 0x87ffd7, 0x87ffff, 0xaf0000, 0xaf005f, 0xaf0087, 0xaf00af, 0xaf00d7, 0xaf00ff,
        0xaf5f00, 0xaf5f5f, 0xaf5f87, 0xaf5faf, 0xaf5fd7, 0xaf5fff, 0xaf8700, 0xaf875f, 0xaf8787, 0xaf87af,
        0xaf87d7, 0xaf87ff, 0xafaf00, 0xafaf5f, 0xafaf87, 0xafafaf, 0xafafd7, 0xafafff, 0xafd700, 0xafd75f,
        0xafd787, 0xafd7af, 0xafd7d7, 0xafd7ff, 0xafff00, 0xafff5f, 0xafff87, 0xafffaf, 0xafffd7, 0xafffff,
        0xd70000, 0xd7005f, 0xd70087, 0xd700af, 0xd700d7, 0xd700ff, 0xd75f00, 0xd75f5f, 0xd75f87, 0xd75faf,
        0xd75fd7, 0xd75fff, 0xd78700, 0xd7875f, 0xd78787, 0xd787af, 0xd787d7, 0xd787ff, 0xd7af00, 0xd7af5f,
        0xd7af87, 0xd7afaf, 0xd7afd7, 0xd7afff, 0xd7d700, 0xd7d75f, 0xd7d787, 0xd7d7af, 0xd7d7d7, 0xd7d7ff,
        0xd7ff00, 0xd7ff5f, 0xd7ff87, 0xd7ffaf, 0xd7ffd7, 0xd7ffff, 0xff0000, 0xff005f, 0xff0087, 0xff00af,
        0xff00d7, 0xff00ff, 0xff5f00, 0xff5f5f, 0xff5f87, 0xff5faf, 0xff5fd7, 0xff5fff, 0xff8700, 0xff875f,
        0xff8787, 0xff87af, 0xff87d7, 0xff87ff, 0xffaf00, 0xffaf5f, 0xffaf87, 0xffafaf, 0xffafd7, 0xffafff,
        0xffd700, 0xffd75f, 0xffd787, 0xffd7af, 0xffd7d7, 0xffd7ff, 0xffff00, 0xffff5f, 0xffff87, 0xffffaf,
        0xffffd7, 0xffffff, 0x080808, 0x121212, 0x1c1c1c, 0x262626, 0x303030, 0x3a3a3a, 0x444444, 0x4e4e4e,
        0x585858, 0x626262, 0x6c6c6c, 0x767676, 0x808080, 0x8a8a8a, 0x949494, 0x9e9e9e, 0xa8a8a8, 0xb2b2b2,
        0xbcbcbc, 0xc6c6c6, 0xd0d0d0, 0xdadada, 0xe4e4e4, 0xeeeeee,
    ];
    unpack_rgb(TABLE[usize::from(index)])
}

/// The closest of the 16 basic colours to a 256-colour palette entry
/// (`colour_256to16`): 0-7 normal, 8-15 bright.
#[must_use]
pub fn palette_to_sixteen(index: u8) -> u8 {
    const TABLE: [u8; 256] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 4, 4, 4, 12, 12, 2, 6, 4, 4, 12, 12, 2, 2, 6,
        4, 12, 12, 2, 2, 2, 6, 12, 12, 10, 10, 10, 10, 14, 12, 10, 10, 10, 10, 10, 14, 1, 5, 4, 4, 12, 12, 3, 8,
        4, 4, 12, 12, 2, 2, 6, 4, 12, 12, 2, 2, 2, 6, 12, 12, 10, 10, 10, 10, 14, 12, 10, 10, 10, 10, 10, 14, 1,
        1, 5, 4, 12, 12, 1, 1, 5, 4, 12, 12, 3, 3, 8, 4, 12, 12, 2, 2, 2, 6, 12, 12, 10, 10, 10, 10, 14, 12, 10,
        10, 10, 10, 10, 14, 1, 1, 1, 5, 12, 12, 1, 1, 1, 5, 12, 12, 1, 1, 1, 5, 12, 12, 3, 3, 3, 7, 12, 12, 10,
        10, 10, 10, 14, 12, 10, 10, 10, 10, 10, 14, 9, 9, 9, 9, 13, 12, 9, 9, 9, 9, 13, 12, 9, 9, 9, 9, 13, 12,
        9, 9, 9, 9, 13, 12, 11, 11, 11, 11, 7, 12, 10, 10, 10, 10, 10, 14, 9, 9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13,
        9, 9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13, 11, 11, 11, 11, 11, 15, 0, 0, 0, 0, 0, 0, 8, 8,
        8, 8, 8, 8, 7, 7, 7, 7, 7, 7, 15, 15, 15, 15, 15, 15,
    ];
    TABLE[usize::from(index)]
}

impl Colour {
    /// Looks up an X11 colour name, ignoring ASCII case (`colour_byname`).
    /// `grey`/`gray` followed by a percentage 0-100 gives that level of grey.
    #[must_use]
    pub fn from_x11_name(name: &[u8]) -> Option<Colour> {
        if name.len() >= 4
            && (name[..4].eq_ignore_ascii_case(b"grey") || name[..4].eq_ignore_ascii_case(b"gray"))
        {
            if name.len() == 4 {
                return Some(Colour::Rgb(0xbe, 0xbe, 0xbe));
            }
            let percent = strtonum(&name[4..], 0, 100).ok()?;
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
}

/// The X11 colour database: each name with its `0xrrggbb` value.
static X11_COLOURS: &[(&str, u32)] = &[
    ("AliceBlue", 0xf0f8ff),
    ("AntiqueWhite", 0xfaebd7),
    ("AntiqueWhite1", 0xffefdb),
    ("AntiqueWhite2", 0xeedfcc),
    ("AntiqueWhite3", 0xcdc0b0),
    ("AntiqueWhite4", 0x8b8378),
    ("BlanchedAlmond", 0xffebcd),
    ("BlueViolet", 0x8a2be2),
    ("CadetBlue", 0x5f9ea0),
    ("CadetBlue1", 0x98f5ff),
    ("CadetBlue2", 0x8ee5ee),
    ("CadetBlue3", 0x7ac5cd),
    ("CadetBlue4", 0x53868b),
    ("CornflowerBlue", 0x6495ed),
    ("DarkBlue", 0x00008b),
    ("DarkCyan", 0x008b8b),
    ("DarkGoldenrod", 0xb8860b),
    ("DarkGoldenrod1", 0xffb90f),
    ("DarkGoldenrod2", 0xeead0e),
    ("DarkGoldenrod3", 0xcd950c),
    ("DarkGoldenrod4", 0x8b6508),
    ("DarkGray", 0xa9a9a9),
    ("DarkGreen", 0x006400),
    ("DarkGrey", 0xa9a9a9),
    ("DarkKhaki", 0xbdb76b),
    ("DarkMagenta", 0x8b008b),
    ("DarkOliveGreen", 0x556b2f),
    ("DarkOliveGreen1", 0xcaff70),
    ("DarkOliveGreen2", 0xbcee68),
    ("DarkOliveGreen3", 0xa2cd5a),
    ("DarkOliveGreen4", 0x6e8b3d),
    ("DarkOrange", 0xff8c00),
    ("DarkOrange1", 0xff7f00),
    ("DarkOrange2", 0xee7600),
    ("DarkOrange3", 0xcd6600),
    ("DarkOrange4", 0x8b4500),
    ("DarkOrchid", 0x9932cc),
    ("DarkOrchid1", 0xbf3eff),
    ("DarkOrchid2", 0xb23aee),
    ("DarkOrchid3", 0x9a32cd),
    ("DarkOrchid4", 0x68228b),
    ("DarkRed", 0x8b0000),
    ("DarkSalmon", 0xe9967a),
    ("DarkSeaGreen", 0x8fbc8f),
    ("DarkSeaGreen1", 0xc1ffc1),
    ("DarkSeaGreen2", 0xb4eeb4),
    ("DarkSeaGreen3", 0x9bcd9b),
    ("DarkSeaGreen4", 0x698b69),
    ("DarkSlateBlue", 0x483d8b),
    ("DarkSlateGray", 0x2f4f4f),
    ("DarkSlateGray1", 0x97ffff),
    ("DarkSlateGray2", 0x8deeee),
    ("DarkSlateGray3", 0x79cdcd),
    ("DarkSlateGray4", 0x528b8b),
    ("DarkSlateGrey", 0x2f4f4f),
    ("DarkTurquoise", 0x00ced1),
    ("DarkViolet", 0x9400d3),
    ("DeepPink", 0xff1493),
    ("DeepPink1", 0xff1493),
    ("DeepPink2", 0xee1289),
    ("DeepPink3", 0xcd1076),
    ("DeepPink4", 0x8b0a50),
    ("DeepSkyBlue", 0x00bfff),
    ("DeepSkyBlue1", 0x00bfff),
    ("DeepSkyBlue2", 0x00b2ee),
    ("DeepSkyBlue3", 0x009acd),
    ("DeepSkyBlue4", 0x00688b),
    ("DimGray", 0x696969),
    ("DimGrey", 0x696969),
    ("DodgerBlue", 0x1e90ff),
    ("DodgerBlue1", 0x1e90ff),
    ("DodgerBlue2", 0x1c86ee),
    ("DodgerBlue3", 0x1874cd),
    ("DodgerBlue4", 0x104e8b),
    ("FloralWhite", 0xfffaf0),
    ("ForestGreen", 0x228b22),
    ("GhostWhite", 0xf8f8ff),
    ("GreenYellow", 0xadff2f),
    ("HotPink", 0xff69b4),
    ("HotPink1", 0xff6eb4),
    ("HotPink2", 0xee6aa7),
    ("HotPink3", 0xcd6090),
    ("HotPink4", 0x8b3a62),
    ("IndianRed", 0xcd5c5c),
    ("IndianRed1", 0xff6a6a),
    ("IndianRed2", 0xee6363),
    ("IndianRed3", 0xcd5555),
    ("IndianRed4", 0x8b3a3a),
    ("LavenderBlush", 0xfff0f5),
    ("LavenderBlush1", 0xfff0f5),
    ("LavenderBlush2", 0xeee0e5),
    ("LavenderBlush3", 0xcdc1c5),
    ("LavenderBlush4", 0x8b8386),
    ("LawnGreen", 0x7cfc00),
    ("LemonChiffon", 0xfffacd),
    ("LemonChiffon1", 0xfffacd),
    ("LemonChiffon2", 0xeee9bf),
    ("LemonChiffon3", 0xcdc9a5),
    ("LemonChiffon4", 0x8b8970),
    ("LightBlue", 0xadd8e6),
    ("LightBlue1", 0xbfefff),
    ("LightBlue2", 0xb2dfee),
    ("LightBlue3", 0x9ac0cd),
    ("LightBlue4", 0x68838b),
    ("LightCoral", 0xf08080),
    ("LightCyan", 0xe0ffff),
    ("LightCyan1", 0xe0ffff),
    ("LightCyan2", 0xd1eeee),
    ("LightCyan3", 0xb4cdcd),
    ("LightCyan4", 0x7a8b8b),
    ("LightGoldenrod", 0xeedd82),
    ("LightGoldenrod1", 0xffec8b),
    ("LightGoldenrod2", 0xeedc82),
    ("LightGoldenrod3", 0xcdbe70),
    ("LightGoldenrod4", 0x8b814c),
    ("LightGoldenrodYellow", 0xfafad2),
    ("LightGray", 0xd3d3d3),
    ("LightGreen", 0x90ee90),
    ("LightGrey", 0xd3d3d3),
    ("LightPink", 0xffb6c1),
    ("LightPink1", 0xffaeb9),
    ("LightPink2", 0xeea2ad),
    ("LightPink3", 0xcd8c95),
    ("LightPink4", 0x8b5f65),
    ("LightSalmon", 0xffa07a),
    ("LightSalmon1", 0xffa07a),
    ("LightSalmon2", 0xee9572),
    ("LightSalmon3", 0xcd8162),
    ("LightSalmon4", 0x8b5742),
    ("LightSeaGreen", 0x20b2aa),
    ("LightSkyBlue", 0x87cefa),
    ("LightSkyBlue1", 0xb0e2ff),
    ("LightSkyBlue2", 0xa4d3ee),
    ("LightSkyBlue3", 0x8db6cd),
    ("LightSkyBlue4", 0x607b8b),
    ("LightSlateBlue", 0x8470ff),
    ("LightSlateGray", 0x778899),
    ("LightSlateGrey", 0x778899),
    ("LightSteelBlue", 0xb0c4de),
    ("LightSteelBlue1", 0xcae1ff),
    ("LightSteelBlue2", 0xbcd2ee),
    ("LightSteelBlue3", 0xa2b5cd),
    ("LightSteelBlue4", 0x6e7b8b),
    ("LightYellow", 0xffffe0),
    ("LightYellow1", 0xffffe0),
    ("LightYellow2", 0xeeeed1),
    ("LightYellow3", 0xcdcdb4),
    ("LightYellow4", 0x8b8b7a),
    ("LimeGreen", 0x32cd32),
    ("MediumAquamarine", 0x66cdaa),
    ("MediumBlue", 0x0000cd),
    ("MediumOrchid", 0xba55d3),
    ("MediumOrchid1", 0xe066ff),
    ("MediumOrchid2", 0xd15fee),
    ("MediumOrchid3", 0xb452cd),
    ("MediumOrchid4", 0x7a378b),
    ("MediumPurple", 0x9370db),
    ("MediumPurple1", 0xab82ff),
    ("MediumPurple2", 0x9f79ee),
    ("MediumPurple3", 0x8968cd),
    ("MediumPurple4", 0x5d478b),
    ("MediumSeaGreen", 0x3cb371),
    ("MediumSlateBlue", 0x7b68ee),
    ("MediumSpringGreen", 0x00fa9a),
    ("MediumTurquoise", 0x48d1cc),
    ("MediumVioletRed", 0xc71585),
    ("MidnightBlue", 0x191970),
    ("MintCream", 0xf5fffa),
    ("MistyRose", 0xffe4e1),
    ("MistyRose1", 0xffe4e1),
    ("MistyRose2", 0xeed5d2),
    ("MistyRose3", 0xcdb7b5),
    ("MistyRose4", 0x8b7d7b),
    ("NavajoWhite", 0xffdead),
    ("NavajoWhite1", 0xffdead),
    ("NavajoWhite2", 0xeecfa1),
    ("NavajoWhite3", 0xcdb38b),
    ("NavajoWhite4", 0x8b795e),
    ("NavyBlue", 0x000080),
    ("OldLace", 0xfdf5e6),
    ("OliveDrab", 0x6b8e23),
    ("OliveDrab1", 0xc0ff3e),
    ("OliveDrab2", 0xb3ee3a),
    ("OliveDrab3", 0x9acd32),
    ("OliveDrab4", 0x698b22),
    ("OrangeRed", 0xff4500),
    ("OrangeRed1", 0xff4500),
    ("OrangeRed2", 0xee4000),
    ("OrangeRed3", 0xcd3700),
    ("OrangeRed4", 0x8b2500),
    ("PaleGoldenrod", 0xeee8aa),
    ("PaleGreen", 0x98fb98),
    ("PaleGreen1", 0x9aff9a),
    ("PaleGreen2", 0x90ee90),
    ("PaleGreen3", 0x7ccd7c),
    ("PaleGreen4", 0x548b54),
    ("PaleTurquoise", 0xafeeee),
    ("PaleTurquoise1", 0xbbffff),
    ("PaleTurquoise2", 0xaeeeee),
    ("PaleTurquoise3", 0x96cdcd),
    ("PaleTurquoise4", 0x668b8b),
    ("PaleVioletRed", 0xdb7093),
    ("PaleVioletRed1", 0xff82ab),
    ("PaleVioletRed2", 0xee799f),
    ("PaleVioletRed3", 0xcd6889),
    ("PaleVioletRed4", 0x8b475d),
    ("PapayaWhip", 0xffefd5),
    ("PeachPuff", 0xffdab9),
    ("PeachPuff1", 0xffdab9),
    ("PeachPuff2", 0xeecbad),
    ("PeachPuff3", 0xcdaf95),
    ("PeachPuff4", 0x8b7765),
    ("PowderBlue", 0xb0e0e6),
    ("RebeccaPurple", 0x663399),
    ("RosyBrown", 0xbc8f8f),
    ("RosyBrown1", 0xffc1c1),
    ("RosyBrown2", 0xeeb4b4),
    ("RosyBrown3", 0xcd9b9b),
    ("RosyBrown4", 0x8b6969),
    ("RoyalBlue", 0x4169e1),
    ("RoyalBlue1", 0x4876ff),
    ("RoyalBlue2", 0x436eee),
    ("RoyalBlue3", 0x3a5fcd),
    ("RoyalBlue4", 0x27408b),
    ("SaddleBrown", 0x8b4513),
    ("SandyBrown", 0xf4a460),
    ("SeaGreen", 0x2e8b57),
    ("SeaGreen1", 0x54ff9f),
    ("SeaGreen2", 0x4eee94),
    ("SeaGreen3", 0x43cd80),
    ("SeaGreen4", 0x2e8b57),
    ("SkyBlue", 0x87ceeb),
    ("SkyBlue1", 0x87ceff),
    ("SkyBlue2", 0x7ec0ee),
    ("SkyBlue3", 0x6ca6cd),
    ("SkyBlue4", 0x4a708b),
    ("SlateBlue", 0x6a5acd),
    ("SlateBlue1", 0x836fff),
    ("SlateBlue2", 0x7a67ee),
    ("SlateBlue3", 0x6959cd),
    ("SlateBlue4", 0x473c8b),
    ("SlateGray", 0x708090),
    ("SlateGray1", 0xc6e2ff),
    ("SlateGray2", 0xb9d3ee),
    ("SlateGray3", 0x9fb6cd),
    ("SlateGray4", 0x6c7b8b),
    ("SlateGrey", 0x708090),
    ("SpringGreen", 0x00ff7f),
    ("SpringGreen1", 0x00ff7f),
    ("SpringGreen2", 0x00ee76),
    ("SpringGreen3", 0x00cd66),
    ("SpringGreen4", 0x008b45),
    ("SteelBlue", 0x4682b4),
    ("SteelBlue1", 0x63b8ff),
    ("SteelBlue2", 0x5cacee),
    ("SteelBlue3", 0x4f94cd),
    ("SteelBlue4", 0x36648b),
    ("VioletRed", 0xd02090),
    ("VioletRed1", 0xff3e96),
    ("VioletRed2", 0xee3a8c),
    ("VioletRed3", 0xcd3278),
    ("VioletRed4", 0x8b2252),
    ("WebGray", 0x808080),
    ("WebGreen", 0x008000),
    ("WebGrey", 0x808080),
    ("WebMaroon", 0x800000),
    ("WebPurple", 0x800080),
    ("WhiteSmoke", 0xf5f5f5),
    ("X11Gray", 0xbebebe),
    ("X11Green", 0x00ff00),
    ("X11Grey", 0xbebebe),
    ("X11Maroon", 0xb03060),
    ("X11Purple", 0xa020f0),
    ("YellowGreen", 0x9acd32),
    ("alice blue", 0xf0f8ff),
    ("antique white", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("aquamarine1", 0x7fffd4),
    ("aquamarine2", 0x76eec6),
    ("aquamarine3", 0x66cdaa),
    ("aquamarine4", 0x458b74),
    ("azure", 0xf0ffff),
    ("azure1", 0xf0ffff),
    ("azure2", 0xe0eeee),
    ("azure3", 0xc1cdcd),
    ("azure4", 0x838b8b),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("bisque1", 0xffe4c4),
    ("bisque2", 0xeed5b7),
    ("bisque3", 0xcdb79e),
    ("bisque4", 0x8b7d6b),
    ("black", 0x000000),
    ("blanched almond", 0xffebcd),
    ("blue violet", 0x8a2be2),
    ("blue", 0x0000ff),
    ("blue1", 0x0000ff),
    ("blue2", 0x0000ee),
    ("blue3", 0x0000cd),
    ("blue4", 0x00008b),
    ("brown", 0xa52a2a),
    ("brown1", 0xff4040),
    ("brown2", 0xee3b3b),
    ("brown3", 0xcd3333),
    ("brown4", 0x8b2323),
    ("burlywood", 0xdeb887),
    ("burlywood1", 0xffd39b),
    ("burlywood2", 0xeec591),
    ("burlywood3", 0xcdaa7d),
    ("burlywood4", 0x8b7355),
    ("cadet blue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chartreuse1", 0x7fff00),
    ("chartreuse2", 0x76ee00),
    ("chartreuse3", 0x66cd00),
    ("chartreuse4", 0x458b00),
    ("chocolate", 0xd2691e),
    ("chocolate1", 0xff7f24),
    ("chocolate2", 0xee7621),
    ("chocolate3", 0xcd661d),
    ("chocolate4", 0x8b4513),
    ("coral", 0xff7f50),
    ("coral1", 0xff7256),
    ("coral2", 0xee6a50),
    ("coral3", 0xcd5b45),
    ("coral4", 0x8b3e2f),
    ("cornflower blue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("cornsilk1", 0xfff8dc),
    ("cornsilk2", 0xeee8cd),
    ("cornsilk3", 0xcdc8b1),
    ("cornsilk4", 0x8b8878),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("cyan1", 0x00ffff),
    ("cyan2", 0x00eeee),
    ("cyan3", 0x00cdcd),
    ("cyan4", 0x008b8b),
    ("dark blue", 0x00008b),
    ("dark cyan", 0x008b8b),
    ("dark goldenrod", 0xb8860b),
    ("dark gray", 0xa9a9a9),
    ("dark green", 0x006400),
    ("dark grey", 0xa9a9a9),
    ("dark khaki", 0xbdb76b),
    ("dark magenta", 0x8b008b),
    ("dark olive green", 0x556b2f),
    ("dark orange", 0xff8c00),
    ("dark orchid", 0x9932cc),
    ("dark red", 0x8b0000),
    ("dark salmon", 0xe9967a),
    ("dark sea green", 0x8fbc8f),
    ("dark slate blue", 0x483d8b),
    ("dark slate gray", 0x2f4f4f),
    ("dark slate grey", 0x2f4f4f),
    ("dark turquoise", 0x00ced1),
    ("dark violet", 0x9400d3),
    ("deep pink", 0xff1493),
    ("deep sky blue", 0x00bfff),
    ("dim gray", 0x696969),
    ("dim grey", 0x696969),
    ("dodger blue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("firebrick1", 0xff3030),
    ("firebrick2", 0xee2c2c),
    ("firebrick3", 0xcd2626),
    ("firebrick4", 0x8b1a1a),
    ("floral white", 0xfffaf0),
    ("forest green", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghost white", 0xf8f8ff),
    ("gold", 0xffd700),
    ("gold1", 0xffd700),
    ("gold2", 0xeec900),
    ("gold3", 0xcdad00),
    ("gold4", 0x8b7500),
    ("goldenrod", 0xdaa520),
    ("goldenrod1", 0xffc125),
    ("goldenrod2", 0xeeb422),
    ("goldenrod3", 0xcd9b1d),
    ("goldenrod4", 0x8b6914),
    ("green yellow", 0xadff2f),
    ("green", 0x00ff00),
    ("green1", 0x00ff00),
    ("green2", 0x00ee00),
    ("green3", 0x00cd00),
    ("green4", 0x008b00),
    ("honeydew", 0xf0fff0),
    ("honeydew1", 0xf0fff0),
    ("honeydew2", 0xe0eee0),
    ("honeydew3", 0xc1cdc1),
    ("honeydew4", 0x838b83),
    ("hot pink", 0xff69b4),
    ("indian red", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("ivory1", 0xfffff0),
    ("ivory2", 0xeeeee0),
    ("ivory3", 0xcdcdc1),
    ("ivory4", 0x8b8b83),
    ("khaki", 0xf0e68c),
    ("khaki1", 0xfff68f),
    ("khaki2", 0xeee685),
    ("khaki3", 0xcdc673),
    ("khaki4", 0x8b864e),
    ("lavender blush", 0xfff0f5),
    ("lavender", 0xe6e6fa),
    ("lawn green", 0x7cfc00),
    ("lemon chiffon", 0xfffacd),
    ("light blue", 0xadd8e6),
    ("light coral", 0xf08080),
    ("light cyan", 0xe0ffff),
    ("light goldenrod yellow", 0xfafad2),
    ("light goldenrod", 0xeedd82),
    ("light gray", 0xd3d3d3),
    ("light green", 0x90ee90),
    ("light grey", 0xd3d3d3),
    ("light pink", 0xffb6c1),
    ("light salmon", 0xffa07a),
    ("light sea green", 0x20b2aa),
    ("light sky blue", 0x87cefa),
    ("light slate blue", 0x8470ff),
    ("light slate gray", 0x778899),
    ("light slate grey", 0x778899),
    ("light steel blue", 0xb0c4de),
    ("light yellow", 0xffffe0),
    ("lime green", 0x32cd32),
    ("lime", 0x00ff00),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("magenta1", 0xff00ff),
    ("magenta2", 0xee00ee),
    ("magenta3", 0xcd00cd),
    ("magenta4", 0x8b008b),
    ("maroon", 0xb03060),
    ("maroon1", 0xff34b3),
    ("maroon2", 0xee30a7),
    ("maroon3", 0xcd2990),
    ("maroon4", 0x8b1c62),
    ("medium aquamarine", 0x66cdaa),
    ("medium blue", 0x0000cd),
    ("medium orchid", 0xba55d3),
    ("medium purple", 0x9370db),
    ("medium sea green", 0x3cb371),
    ("medium slate blue", 0x7b68ee),
    ("medium spring green", 0x00fa9a),
    ("medium turquoise", 0x48d1cc),
    ("medium violet red", 0xc71585),
    ("midnight blue", 0x191970),
    ("mint cream", 0xf5fffa),
    ("misty rose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajo white", 0xffdead),
    ("navy blue", 0x000080),
    ("navy", 0x000080),
    ("old lace", 0xfdf5e6),
    ("olive drab", 0x6b8e23),
    ("olive", 0x808000),
    ("orange red", 0xff4500),
    ("orange", 0xffa500),
    ("orange1", 0xffa500),
    ("orange2", 0xee9a00),
    ("orange3", 0xcd8500),
    ("orange4", 0x8b5a00),
    ("orchid", 0xda70d6),
    ("orchid1", 0xff83fa),
    ("orchid2", 0xee7ae9),
    ("orchid3", 0xcd69c9),
    ("orchid4", 0x8b4789),
    ("pale goldenrod", 0xeee8aa),
    ("pale green", 0x98fb98),
    ("pale turquoise", 0xafeeee),
    ("pale violet red", 0xdb7093),
    ("papaya whip", 0xffefd5),
    ("peach puff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("pink1", 0xffb5c5),
    ("pink2", 0xeea9b8),
    ("pink3", 0xcd919e),
    ("pink4", 0x8b636c),
    ("plum", 0xdda0dd),
    ("plum1", 0xffbbff),
    ("plum2", 0xeeaeee),
    ("plum3", 0xcd96cd),
    ("plum4", 0x8b668b),
    ("powder blue", 0xb0e0e6),
    ("purple", 0xa020f0),
    ("purple1", 0x9b30ff),
    ("purple2", 0x912cee),
    ("purple3", 0x7d26cd),
    ("purple4", 0x551a8b),
    ("rebecca purple", 0x663399),
    ("red", 0xff0000),
    ("red1", 0xff0000),
    ("red2", 0xee0000),
    ("red3", 0xcd0000),
    ("red4", 0x8b0000),
    ("rosy brown", 0xbc8f8f),
    ("royal blue", 0x4169e1),
    ("saddle brown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("salmon1", 0xff8c69),
    ("salmon2", 0xee8262),
    ("salmon3", 0xcd7054),
    ("salmon4", 0x8b4c39),
    ("sandy brown", 0xf4a460),
    ("sea green", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("seashell1", 0xfff5ee),
    ("seashell2", 0xeee5de),
    ("seashell3", 0xcdc5bf),
    ("seashell4", 0x8b8682),
    ("sienna", 0xa0522d),
    ("sienna1", 0xff8247),
    ("sienna2", 0xee7942),
    ("sienna3", 0xcd6839),
    ("sienna4", 0x8b4726),
    ("silver", 0xc0c0c0),
    ("sky blue", 0x87ceeb),
    ("slate blue", 0x6a5acd),
    ("slate gray", 0x708090),
    ("slate grey", 0x708090),
    ("snow", 0xfffafa),
    ("snow1", 0xfffafa),
    ("snow2", 0xeee9e9),
    ("snow3", 0xcdc9c9),
    ("snow4", 0x8b8989),
    ("spring green", 0x00ff7f),
    ("steel blue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("tan1", 0xffa54f),
    ("tan2", 0xee9a49),
    ("tan3", 0xcd853f),
    ("tan4", 0x8b5a2b),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("thistle1", 0xffe1ff),
    ("thistle2", 0xeed2ee),
    ("thistle3", 0xcdb5cd),
    ("thistle4", 0x8b7b8b),
    ("tomato", 0xff6347),
    ("tomato1", 0xff6347),
    ("tomato2", 0xee5c42),
    ("tomato3", 0xcd4f39),
    ("tomato4", 0x8b3626),
    ("turquoise", 0x40e0d0),
    ("turquoise1", 0x00f5ff),
    ("turquoise2", 0x00e5ee),
    ("turquoise3", 0x00c5cd),
    ("turquoise4", 0x00868b),
    ("violet red", 0xd02090),
    ("violet", 0xee82ee),
    ("web gray", 0x808080),
    ("web green", 0x008000),
    ("web grey", 0x808080),
    ("web maroon", 0x800000),
    ("web purple", 0x800080),
    ("wheat", 0xf5deb3),
    ("wheat1", 0xffe7ba),
    ("wheat2", 0xeed8ae),
    ("wheat3", 0xcdba96),
    ("wheat4", 0x8b7e66),
    ("white smoke", 0xf5f5f5),
    ("white", 0xffffff),
    ("x11 gray", 0xbebebe),
    ("x11 green", 0x00ff00),
    ("x11 grey", 0xbebebe),
    ("x11 maroon", 0xb03060),
    ("x11 purple", 0xa020f0),
    ("yellow green", 0x9acd32),
    ("yellow", 0xffff00),
    ("yellow1", 0xffff00),
    ("yellow2", 0xeeee00),
    ("yellow3", 0xcdcd00),
    ("yellow4", 0x8b8b00),
];

impl Colour {
    /// Parses a colour as terminals report it and OSC 4/10/11/12 set it
    /// (`colour_parseX11`): `rgb:rr/gg/bb`, `rgb:rrrr/gggg/bbbb`, `#rrggbb`,
    /// `#rrrrggggbbbb`, `r,g,b`, `cmyk:`/`cmy:` fractions, or an X11 name
    /// with surrounding spaces.
    pub fn parse_x11(spec: &[u8]) -> Result<Colour, InvalidColour> {
        let (logged, colour) = match parse_x11_numeric(spec) {
            Some(colour) => (spec, Some(colour)),
            None => {
                // A name: trim surrounding spaces; the log shows the value from
                // its first non-space byte, as C did.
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
        // C logged its failure value -1, which prints as "none".
        crate::log_debug!("colour_parseX11: {} = {}", LogBytes(logged), colour.unwrap_or(Colour::Unset));
        colour.ok_or(InvalidColour)
    }
}

/// The numeric forms of `colour_parseX11`, tried in its order with its
/// `sscanf` patterns.
fn parse_x11_numeric(spec: &[u8]) -> Option<Colour> {
    // Step 1: 8-bit components. The exact lengths are tmux's; they keep the
    // two-digit patterns off the four-digit forms.
    let eight_bit = scan_components(spec, b"rgb:", b"/", |cursor| cursor.hex(2))
        .filter(|_| spec.len() == 12)
        .or_else(|| scan_components(spec, b"#", b"", |cursor| cursor.hex(2)).filter(|_| spec.len() == 7))
        .or_else(|| scan_components(spec, b"", b",", SscanfCursor::decimal));
    if let Some([red, green, blue]) = eight_bit {
        return Some(Colour::Rgb(red as u8, green as u8, blue as u8));
    }

    // Step 2: 16-bit components, of which the high byte is kept.
    let sixteen_bit = scan_components(spec, b"rgb:", b"/", |cursor| cursor.hex(4))
        .filter(|_| spec.len() == 18)
        .or_else(|| scan_components(spec, b"#", b"", |cursor| cursor.hex(4)).filter(|_| spec.len() == 13));
    if let Some([red, green, blue]) = sixteen_bit {
        return Some(Colour::Rgb((red >> 8) as u8, (green >> 8) as u8, (blue >> 8) as u8));
    }

    // Step 3: ink fractions, each within 0..=1; CMY has no black ink.
    let inks = scan_components(spec, b"cmyk:", b"/", SscanfCursor::double).or_else(|| {
        scan_components(spec, b"cmy:", b"/", SscanfCursor::double)
            .map(|[cyan, magenta, yellow]| [cyan, magenta, yellow, 0.0])
    })?;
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

/// Reads a byte string the way glibc `sscanf` does for the few conversions
/// tmux's `colour_parseX11` used, so that odd input (signs, `0x` prefixes,
/// white space before numbers, trailing bytes) is accepted exactly as before.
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
    /// Consumes the next byte if `accept` allows it.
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

    /// Consumes the longest run of bytes `accept` allows.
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

    /// Format text between conversions, which must match byte for byte.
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

    /// `%0<width>x` into an `unsigned int`. A sign and a `0x` prefix count
    /// toward `width` but are not digits, so a field of only those fails;
    /// `-` negates the value as `strtoul` does.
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
    /// the `int` store keeps the low 32 bits.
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
    /// wants a value within 0..=1 and rejects those anyway.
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
            core::str::from_utf8(body)
                .ok()?
                .parse::<f64>()
                .ok()?
        };
        Some(if negative { -magnitude } else { magnitude })
    }
}

/// A pane's colour overrides: default foreground and background, plus the
/// palette entries set by OSC 4 and by the `pane-colours` option.
///
/// An absent table means "nothing set", which differs from a table of `None`
/// only in that clearing an entry of an absent table reports no change.
#[derive(Clone, Default)]
pub struct ColourPalette {
    foreground: Colour,
    background: Colour,
    /// Entries set by the application (OSC 4); these win over the option.
    overrides: Option<Box<PaletteTable>>,
    /// Entries from the `pane-colours` option.
    option_entries: Option<Box<PaletteTable>>,
}

type PaletteTable = [Option<Colour>; 256];

impl ColourPalette {
    /// The pane's default foreground, before indexed palette substitution.
    pub fn foreground(&self) -> Colour {
        self.foreground
    }

    /// The pane's default background, before indexed palette substitution.
    pub fn background(&self) -> Colour {
        self.background
    }

    /// Applies a default foreground from options or OSC 10/110.
    pub fn set_foreground(&mut self, colour: Colour) {
        self.foreground = colour;
    }

    /// Applies a default background from options or OSC 11/111.
    pub fn set_background(&mut self, colour: Colour) {
        self.background = colour;
    }

    /// The replacement for `colour` if the palette overrides it
    /// (`colour_palette_get`). Only the sixteen basic colours and palette
    /// entries can be overridden; the bright ones map to entries 8-15.
    /// [`Unset`](Colour::Unset) never is: tmux finds no entry for -1 in a pane
    /// without palette tables, and with them indexes out of bounds.
    #[must_use]
    pub fn get(&self, colour: Colour) -> Option<Colour> {
        let index = match colour {
            Colour::Basic(ansi) => ansi.index(),
            Colour::Bright(ansi) => 8 + ansi.index(),
            Colour::Palette(index) => index,
            _ => return None,
        };
        [&self.overrides, &self.option_entries]
            .into_iter()
            .find_map(|table| table.as_ref()?[usize::from(index)])
    }

    /// Sets or clears (`None`) an application override (`colour_palette_set`);
    /// returns whether anything may have changed.
    pub fn set(&mut self, index: u8, colour: Option<Colour>) -> bool {
        if colour.is_none()
            && self
                .overrides
                .is_none()
        {
            return false;
        }
        self.overrides
            .get_or_insert_with(|| Box::new([None; 256]))[usize::from(index)] = colour;
        true
    }

    /// Drops the application's changes (`colour_palette_clear`); the
    /// `pane-colours` entries stay.
    pub fn reset(&mut self) {
        self.foreground = Colour::Default;
        self.background = Colour::Default;
        self.overrides = None;
    }

    /// Reloads the `pane-colours` entries (`colour_palette_from_option`).
    pub fn update_from_options(&mut self, core: &CoreState, owner: OptionOwner) {
        self.option_entries = core
            .options(owner)
            .with_entry(b"pane-colours", |option| {
                let option = option.expect("pane-colours has a global default");
                option
                    .array_items()
                    .next()?;
                let mut table = Box::new([None; 256]);
                for (index, entry) in (0..).zip(table.iter_mut()) {
                    let item = option.array_item_at(index);
                    *entry = item.and_then(|item| {
                        // The option only accepts parsed colours, so the number decodes.
                        Colour::try_from(item.number() as i32).ok()
                    });
                }
                Some(table)
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str) -> Result<Colour, InvalidColour> {
        Colour::try_from(name.as_bytes())
    }

    /// Every colour except the 16.7M RGB values, which are sampled.
    fn sample_colours() -> Vec<Colour> {
        let mut colours = vec![Colour::Default, Colour::Terminal];
        colours.extend(AnsiColour::ALL.map(Colour::Basic));
        colours.extend(AnsiColour::ALL.map(Colour::Bright));
        colours.extend((0..=255).map(Colour::Palette));
        colours.extend(ThemeColour::ALL.map(Colour::Theme));
        colours.extend(
            [(0, 0, 0), (0xff, 0xff, 0xff), (0x0a, 0xb0, 0xff), (0x12, 0x34, 0x56)]
                .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
        );
        colours
    }

    mod encoding {
        use super::*;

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
        use super::*;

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
            let parse_x11 = |spec: &str| Colour::parse_x11(spec.as_bytes()).ok();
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
                assert_eq!(Colour::parse_x11(spec.as_bytes()).ok(), expected, "{spec:?}");
            }
        }
    }

    mod conversions {
        use super::*;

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
        fn finds_the_nearest_palette_entry() {
            assert_eq!(nearest_palette_index(0, 0, 0), 16);
            assert_eq!(nearest_palette_index(0xff, 0xff, 0xff), 231);
            assert_eq!(nearest_palette_index(0x5f, 0x87, 0xaf), 67);
            assert_eq!(nearest_palette_index(128, 128, 128), 244);
            assert_eq!(nearest_palette_index(1, 1, 1), 16);
        }

        #[test]
        fn maps_the_palette_to_sixteen_colours() {
            for index in 0..16 {
                assert_eq!(palette_to_sixteen(index), index);
            }
            assert_eq!(palette_to_sixteen(17), 4);
            assert_eq!(palette_to_sixteen(196), 9);
            assert_eq!(palette_to_sixteen(255), 15);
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
            let escape = |colour: Colour, background| colour.to_escape(None, background);
            let theme = Colour::Theme(ThemeColour::Green);
            assert_eq!(escape(theme, false).as_deref(), Some("\x1b[32m"));
            assert_eq!(escape(Colour::Default, true).as_deref(), Some("\x1b[49m"));
            assert_eq!(escape(Colour::Unset, false).as_deref(), Some("\x1b[39m"));
            assert_eq!(escape(Colour::Bright(AnsiColour::Red), true).as_deref(), Some("\x1b[101m"));
            assert_eq!(escape(Colour::Palette(200), false).as_deref(), Some("\x1b[38;5;200m"));
            let rgb = Colour::Rgb(1, 2, 3);
            assert_eq!(escape(rgb, true).as_deref(), Some("\x1b[48;2;1;2;3m"));
        }
    }

    mod palette {
        use super::*;

        /// Given an empty pane-colours option, when reloaded, then no option table is retained.
        #[test]
        fn empty_option_reload_discards_entries_but_keeps_application_overrides() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut palette = ColourPalette::default();
            palette.set(5, Some(Colour::Palette(50)));
            {
                let mut options = core
                    .global_window_options()
                    .borrow_mut();
                let definition =
                    crate::config::options::OptionDef::find(b"pane-colours").expect("pane-colours definition");
                options.set_default(&core, definition);
                let option = options
                    .get_only_mut(b"pane-colours")
                    .expect("pane-colours default");
                option
                    .array_set(&core, b"6", b"colour101", false)
                    .expect("set option colour");
            }
            palette.update_from_options(&core, OptionOwner::GlobalWindow);
            assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));
            {
                let mut options = core
                    .global_window_options()
                    .borrow_mut();
                let option = options
                    .get_only_mut(b"pane-colours")
                    .expect("pane-colours default");
                option.array_clear();
            }

            // When
            palette.update_from_options(&core, OptionOwner::GlobalWindow);

            // Then
            assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(50)));
            assert_eq!(palette.get(Colour::Palette(6)), None);
            assert!(
                palette
                    .option_entries
                    .is_none()
            );
        }

        /// Given cloned application colours, when one palette resets, then the clone keeps its overrides.
        #[test]
        fn resetting_does_not_change_a_cloned_palette() {
            // Given
            let mut palette = ColourPalette {
                foreground: Colour::Palette(1),
                background: Colour::Rgb(2, 3, 4),
                ..ColourPalette::default()
            };
            palette.set(9, Some(Colour::Palette(42)));
            let copy = palette.clone();

            // When
            palette.reset();

            // Then
            assert_eq!((palette.foreground, palette.background), (Colour::Default, Colour::Default));
            assert_eq!((copy.foreground, copy.background), (Colour::Palette(1), Colour::Rgb(2, 3, 4)));
            assert_eq!(palette.get(Colour::Palette(9)), None);
            assert_eq!(copy.get(Colour::Palette(9)), Some(Colour::Palette(42)));
        }

        #[test]
        fn starts_empty_with_default_colours() {
            let palette = ColourPalette::default();
            assert_eq!(palette.foreground, Colour::Default);
            assert_eq!(palette.background, Colour::Default);
            for colour in sample_colours()
                .into_iter()
                .chain([Colour::Unset])
            {
                assert_eq!(palette.get(colour), None);
            }
        }

        #[test]
        fn overrides_the_sixteen_colours_and_palette_entries() {
            let mut palette = ColourPalette::default();
            let pink = Colour::Rgb(0xff, 0, 0x80);
            assert!(palette.set(1, Some(pink)));
            assert!(palette.set(9, Some(pink)));
            assert!(palette.set(200, Some(pink)));
            assert_eq!(palette.get(Colour::Basic(AnsiColour::Red)), Some(pink));
            assert_eq!(palette.get(Colour::Palette(1)), Some(pink));
            assert_eq!(palette.get(Colour::Bright(AnsiColour::Red)), Some(pink));
            assert_eq!(palette.get(Colour::Palette(200)), Some(pink));
            assert_eq!(palette.get(Colour::Palette(2)), None);
            for colour in [Colour::Default, Colour::Terminal, Colour::Unset, pink] {
                assert_eq!(palette.get(colour), None);
            }
        }

        #[test]
        fn clearing_reports_a_change_only_once_something_was_set() {
            let mut palette = ColourPalette::default();
            assert!(!palette.set(3, None));
            assert!(palette.set(3, Some(Colour::Palette(4))));
            assert!(palette.set(3, None));
            assert_eq!(palette.get(Colour::Palette(3)), None);
        }

        #[test]
        fn application_entries_win_over_the_option_and_reset_keeps_it() {
            let mut palette = ColourPalette::default();
            let mut option_entries = Box::new([None; 256]);
            option_entries[5] = Some(Colour::Palette(100));
            option_entries[6] = Some(Colour::Palette(101));
            palette.option_entries = Some(option_entries);
            palette.foreground = Colour::Palette(1);
            assert!(palette.set(5, Some(Colour::Palette(50))));
            assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(50)));
            assert_eq!(palette.get(Colour::Palette(6)), Some(Colour::Palette(101)));

            palette.reset();
            assert_eq!(palette.foreground, Colour::Default);
            assert_eq!(palette.get(Colour::Palette(5)), Some(Colour::Palette(100)));
        }
    }
}
