use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::config::options::{OptionOwner, OptionView};
pub use crate::format::FormatTree;
use crate::format::{FormatFlags, FormatTag};
use crate::platform::compat::strtonum::strtonum;
use crate::terminal::attributes::InvalidAttributes;
use crate::terminal::colour::{AnsiColour, Colour, InvalidColour};
use crate::terminal::grid::{Cell, CellAttributes, CellFlags, GRID_DEFAULT_CELL};
use crate::terminal::hyperlinks::{Hyperlink, HyperlinkStore, Hyperlinks, LinkId};
use crate::terminal::utf8::Utf8Char;
use std::cell::RefCell;
use std::rc::Rc;

pub use crate::format::draw::{StyleLine, StyleRange};

/// A parsed style (tmux `struct style`): the cell text is drawn with, plus the
/// status-line directives `#[...]` can carry (alignment, lists, ranges, fill,
/// width and padding, default-colour changes, a hyperlink).
///
/// [`Default`] is tmux's default style, the starting point of `From<Cell>`.
#[derive(Copy, Clone)]
pub struct Style {
    pub cell: Cell,
    /// `ignore`: `#[...]` in the text that follows is drawn literally.
    pub ignore: bool,
    /// `dim=N%`: how far to fade the colours towards the background, 0 to 100.
    pub dim: u32,
    pub fill: Colour,
    pub align: Align,
    pub list: List,
    pub range_type: RangeType,
    /// The pane, window or session id, or control number, of the range.
    pub range_argument: u32,
    /// The name of a `user|` range.
    pub range_string: RangeString,
    /// `width=N` cells, or `N%` of the available width with `width_percentage`;
    /// `None` leaves the width to whoever draws the style.
    pub width: Option<u32>,
    pub width_percentage: bool,
    /// `pad=N` cells; `None` leaves the padding to whoever draws the style.
    pub pad: Option<u32>,
    pub default_type: DefaultType,
    pub link: Option<LinkId>,
}
impl Style {
    /// tmux's `style_default`. Usable in `static`s, where [`Default`] is not.
    const DEFAULT: Style = Style {
        cell: Cell {
            character: Utf8Char::from_byte(b' '),
            attributes: CellAttributes::empty(),
            flags: CellFlags::empty(),
            foreground: Colour::Default,
            background: Colour::Default,
            // As in tmux: the default style's underline colour is 0, not default.
            underline_colour: Colour::Basic(AnsiColour::Black),
            link: None,
        },
        ignore: false,
        dim: 0,
        fill: Colour::Default,
        align: Align::Default,
        list: List::Off,
        range_type: RangeType::None,
        range_argument: 0,
        range_string: RangeString::EMPTY,
        width: None,
        width_percentage: false,
        pad: None,
        default_type: DefaultType::Base,
        link: None,
    };

    /// The scrollbar width a pane's resolved scrollbar style gives, as the C `int`
    /// the layout arithmetic uses. [`pane_scrollbar_style`] always sets it; 0 is
    /// the width of a style never resolved, as in a zeroed tmux pane.
    pub fn scrollbar_width(&self) -> i32 {
        // Layout arithmetic takes a C `int`; widths past `i32::MAX` keep the low bits.
        self.width
            .map_or(0, |width| width as i32)
    }

    /// The scrollbar padding, as [`Style::scrollbar_width`] gives the width.
    pub fn scrollbar_pad(&self) -> i32 {
        // Same narrowing as [`Style::scrollbar_width`].
        self.pad
            .map_or(0, |pad| pad as i32)
    }

    /// Parses option text as either a full style or a bare foreground colour.
    pub(crate) fn parse_option(
        &mut self,
        links: &StyleHyperlinkStore,
        text: &[u8],
        colour_only: bool,
    ) -> Result<(), InvalidStyle> {
        if colour_only {
            self.parse_colour(GRID_DEFAULT_CELL, text)
                .map_err(InvalidStyle::from)
        } else {
            self.parse(links, GRID_DEFAULT_CELL, text)
        }
    }

    /// Resets to `base` and parses a foreground colour; empty text leaves it unset.
    pub fn parse_colour(&mut self, base: Cell, text: &[u8]) -> Result<(), InvalidColour> {
        *self = Style::from(base);
        if text.is_empty() {
            self.cell
                .foreground = Colour::Unset;
            return Ok(());
        }
        self.cell
            .foreground = colour_or_base(Colour::try_from(text)?, base.foreground);
        Ok(())
    }

    /// Applies tmux style directives in order, using `base` for defaults and
    /// `links` for `link=` URIs. A rejected text leaves this style unchanged.
    pub fn parse(&mut self, links: &StyleHyperlinkStore, base: Cell, text: &[u8]) -> Result<(), InvalidStyle> {
        if text.is_empty() {
            return Ok(());
        }
        let saved = *self;
        crate::log_debug!("style_parse: {}", LogBytes(text));
        let parsed = text
            .split(|byte| DIRECTIVE_SEPARATORS.contains(byte))
            .filter(|directive| !directive.is_empty())
            .try_for_each(|directive| apply_directive(self, links, &base, directive));
        if parsed.is_err() {
            *self = saved;
        }
        parsed
    }
}
impl Default for Style {
    /// tmux's default style: default colours and no status-line directives.
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}
impl From<Cell> for Style {
    /// tmux's `style_set`: the default style, drawn with `cell`.
    #[inline]
    fn from(cell: Cell) -> Self {
        Style {
            cell,
            ..Style::DEFAULT
        }
    }
}
/// Where a style puts the text that follows in the status line (`align=`).
///
/// The discriminants are tmux's `enum style_align`: the format drawing and fuzzy
/// matching code index per-alignment tables with them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Align {
    #[default]
    Default = 0,
    Left = 1,
    Centre = 2,
    Right = 3,
    AbsoluteCentre = 4,
}
/// What the text that follows is to a status-line list (`list=`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum List {
    /// Not part of a list (`nolist`).
    #[default]
    Off = 0,
    /// A list item.
    On = 1,
    /// The list item to keep visible when the list is too long.
    Focus = 2,
    /// Drawn at the left when the list is cut off there.
    LeftMarker = 3,
    /// Drawn at the right when the list is cut off there.
    RightMarker = 4,
}
/// The kind of mouse range the text that follows makes (`range=`).
///
/// The discriminants are tmux's `enum style_range_type`, which the format
/// drawing log prints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum RangeType {
    /// Not a range (`norange`).
    #[default]
    None = 0,
    Left = 1,
    Right = 2,
    /// `pane|%N`: the argument is the pane id.
    Pane = 3,
    /// `window|N`: the argument is the window index.
    Window = 4,
    /// `session|$N`: the argument is the session id.
    Session = 5,
    /// `user|NAME`: the name is the range string.
    User = 6,
    /// `control|N`: the argument is the control number, 0 to 9.
    Control = 7,
}
/// How a style changes the default colours of the text that follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DefaultType {
    /// No change.
    #[default]
    Base = 0,
    /// `push-default`: this style's colours become the default.
    Push = 1,
    /// `pop-default`: back to the base default.
    Pop = 2,
    /// `set-default`: this style's colours become the base and current default.
    Set = 3,
}
/// The name of a `user|` range: at most 15 bytes, as tmux keeps it in a
/// `char[16]`.
///
/// Bytes past the length stay zero, so the derived equality compares names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RangeString {
    bytes: [u8; RangeString::CAPACITY],
    len: u8,
}
impl RangeString {
    /// The longest name kept; tmux's `char[16]` less its NUL.
    pub const CAPACITY: usize = 15;
    const EMPTY: RangeString = RangeString {
        bytes: [0; Self::CAPACITY],
        len: 0,
    };

    /// The first [`RangeString::CAPACITY`] bytes of `name`: tmux's `strlcpy`
    /// cuts longer names, even inside a UTF-8 sequence.
    #[must_use]
    pub fn truncated(name: &[u8]) -> Self {
        let kept = &name[..name
            .len()
            .min(Self::CAPACITY)];
        let mut range_string = Self::EMPTY;
        range_string.bytes[..kept.len()].copy_from_slice(kept);
        range_string.len = kept.len() as u8;
        range_string
    }

    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// A style text [`Style::parse`] rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidStyle;

impl From<InvalidColour> for InvalidStyle {
    #[inline]
    fn from(_: InvalidColour) -> Self {
        InvalidStyle
    }
}

impl From<InvalidAttributes> for InvalidStyle {
    #[inline]
    fn from(_: InvalidAttributes) -> Self {
        InvalidStyle
    }
}

/// Bytes between the directives of a style text.
const DIRECTIVE_SEPARATORS: &[u8] = b" ,\n";
/// The longest directive tmux reads: it copies each into a 256-byte buffer.
const MAX_DIRECTIVE_LEN: usize = 255;

// Keyword spellings, shared by the parser and `style_tostring`. The values
// missing from a table (`Off`, `Default`, `Base`) print nothing.
const LIST_KEYWORDS: [(List, &[u8]); 4] = [
    (List::On, b"on"),
    (List::Focus, b"focus"),
    (List::LeftMarker, b"left-marker"),
    (List::RightMarker, b"right-marker"),
];
const ALIGN_KEYWORDS: [(Align, &[u8]); 4] = [
    (Align::Left, b"left"),
    (Align::Centre, b"centre"),
    (Align::Right, b"right"),
    (Align::AbsoluteCentre, b"absolute-centre"),
];
const DEFAULT_TYPE_KEYWORDS: [(DefaultType, &[u8]); 3] = [
    (DefaultType::Push, b"push-default"),
    (DefaultType::Pop, b"pop-default"),
    (DefaultType::Set, b"set-default"),
];

const PANE_SCROLLBARS_DEFAULT_PADDING: u32 = 0;
const PANE_SCROLLBARS_DEFAULT_WIDTH: u32 = 1;
const PANE_SCROLLBARS_CHARACTER: u8 = b' ';

/// The role-local registry for `link=` URIs, created on first use.
pub(crate) struct StyleHyperlinkStore {
    hyperlinks: RefCell<Option<Hyperlinks>>,
    store: Rc<RefCell<HyperlinkStore>>,
}

impl StyleHyperlinkStore {
    /// Creates the style registry within a role's shared hyperlink store.
    pub(crate) fn with_store(store: Rc<RefCell<HyperlinkStore>>) -> Self {
        Self {
            hyperlinks: RefCell::new(None),
            store,
        }
    }

    fn put(&self, uri: &[u8]) -> Option<LinkId> {
        let mut hyperlinks = self
            .hyperlinks
            .borrow_mut();
        hyperlinks
            .get_or_insert_with(|| Hyperlinks::new(Rc::clone(&self.store)))
            .put(uri, Some(uri))
    }

    /// The hyperlink `link` names. The `Rc` keeps it alive after the store changes,
    /// so no borrow of the store escapes.
    fn resolve(&self, link: LinkId) -> Option<Rc<Hyperlink>> {
        self.hyperlinks
            .borrow()
            .as_ref()?
            .get(link)
    }
}

/// Applies one directive of a style text.
///
/// The checks run in tmux's order, which decides between overlapping forms:
/// the `no` prefix only after the `no...` keywords, attribute names last.
fn apply_directive(
    style: &mut Style,
    links: &StyleHyperlinkStore,
    base: &Cell,
    directive: &[u8],
) -> Result<(), InvalidStyle> {
    if directive.len() > MAX_DIRECTIVE_LEN {
        return Err(InvalidStyle);
    }
    crate::log_debug!("style_parse: {}", LogBytes(directive));
    let is = |keyword: &[u8]| directive.eq_ignore_ascii_case(keyword);
    // tmux takes `list=` and `link=` with an empty value; every other `key=`
    // needs one, or the directive is read as something else.
    let value = |key: &[u8]| strip_prefix_ignore_case(directive, key);
    let non_empty_value = |key: &[u8]| value(key).filter(|found| !found.is_empty());

    if is(b"default") {
        let cell = &mut style.cell;
        cell.foreground = base.foreground;
        cell.background = base.background;
        cell.underline_colour = base.underline_colour;
        cell.attributes = base.attributes;
        cell.flags = base.flags;
        style.link = None;
    } else if is(b"ignore") {
        style.ignore = true;
    } else if is(b"noignore") {
        style.ignore = false;
    } else if let Some(default_type) = keyword_value(&DEFAULT_TYPE_KEYWORDS, directive) {
        style.default_type = default_type;
    } else if is(b"nolist") {
        style.list = List::Off;
    } else if let Some(name) = value(b"list=") {
        style.list = keyword_value(&LIST_KEYWORDS, name).ok_or(InvalidStyle)?;
    } else if is(b"norange") {
        (style.range_type, style.range_argument, style.range_string) = (RangeType::None, 0, RangeString::EMPTY);
    } else if let Some(range) = non_empty_value(b"range=") {
        if let Some(parsed) = parse_range(range)? {
            (style.range_type, style.range_argument, style.range_string) = parsed;
        }
    } else if is(b"noalign") {
        style.align = Align::Default;
    } else if let Some(name) = non_empty_value(b"align=") {
        style.align = keyword_value(&ALIGN_KEYWORDS, name).ok_or(InvalidStyle)?;
    } else if let Some(colour) = non_empty_value(b"fill=") {
        style.fill = Colour::try_from(colour)?;
    } else if let Some(percent) = non_empty_value(b"dim=") {
        style.dim = parse_count(
            percent
                .strip_suffix(b"%")
                .unwrap_or(percent),
            100,
        )?;
    } else if directive.len() > 3 && directive[1..3].eq_ignore_ascii_case(b"g=") {
        // `fg=` or `bg=`: as in tmux, the colour is read before the key's letter.
        let colour = Colour::try_from(&directive[3..])?;
        match directive[0] {
            b'f' | b'F' => {
                style
                    .cell
                    .foreground = colour_or_base(colour, base.foreground)
            }
            b'b' | b'B' => {
                style
                    .cell
                    .background = colour_or_base(colour, base.background)
            }
            _ => return Err(InvalidStyle),
        }
    } else if let Some(colour) = non_empty_value(b"us=") {
        style
            .cell
            .underline_colour = colour_or_base(Colour::try_from(colour)?, base.underline_colour);
    } else if is(b"none") {
        style
            .cell
            .attributes = CellAttributes::empty();
    } else if let Some(name) = non_empty_value(b"no") {
        // tmux compares these two names case-sensitively.
        match name {
            b"link" => style.link = None,
            b"attr" => style
                .cell
                .attributes
                .insert(CellAttributes::NO_ATTRIBUTES),
            attributes => style
                .cell
                .attributes
                .remove(CellAttributes::try_from(attributes)?),
        }
    } else if let Some(width) = non_empty_value(b"width=") {
        if let Some(percent) = width.strip_suffix(b"%") {
            style.width = Some(parse_count(percent, 100)?);
            style.width_percentage = true;
        } else {
            style.width = stored_count(parse_count(width, u32::MAX)?);
            style.width_percentage = false;
        }
    } else if let Some(pad) = non_empty_value(b"pad=") {
        style.pad = stored_count(parse_count(pad, u32::MAX)?);
    } else if let Some(uri) = value(b"link=") {
        style.link = if uri.is_empty() { None } else { links.put(uri) };
    } else {
        style
            .cell
            .attributes
            .insert(CellAttributes::try_from(directive)?);
    }
    Ok(())
}

/// The type, argument and name a `range=` value sets; `None` for a kind tmux
/// does not know, which it ignores.
fn parse_range(value: &[u8]) -> Result<Option<(RangeType, u32, RangeString)>, InvalidStyle> {
    // Step 1: split `kind|argument`; a `|` must be followed by the argument.
    let (kind, argument) = match value
        .iter()
        .position(|&byte| byte == b'|')
    {
        Some(bar) if bar + 1 == value.len() => return Err(InvalidStyle),
        Some(bar) => (&value[..bar], Some(&value[bar + 1..])),
        None => (value, None),
    };
    let is = |name: &[u8]| kind.eq_ignore_ascii_case(name);
    let no_argument = || {
        argument
            .is_none()
            .then_some(())
            .ok_or(InvalidStyle)
    };
    let required = || argument.ok_or(InvalidStyle);
    let marked = |marker: &[u8]| {
        required()?
            .strip_prefix(marker)
            .ok_or(InvalidStyle)
    };

    // Step 2: each kind's argument.
    let range = if is(b"left") {
        no_argument()?;
        (RangeType::Left, 0, RangeString::EMPTY)
    } else if is(b"right") {
        no_argument()?;
        (RangeType::Right, 0, RangeString::EMPTY)
    } else if is(b"control") {
        (RangeType::Control, parse_count(required()?, 9)?, RangeString::EMPTY)
    } else if is(b"pane") {
        (RangeType::Pane, parse_count(marked(b"%")?, u32::MAX)?, RangeString::EMPTY)
    } else if is(b"window") {
        (RangeType::Window, parse_count(required()?, u32::MAX)?, RangeString::EMPTY)
    } else if is(b"session") {
        (RangeType::Session, parse_count(marked(b"$")?, u32::MAX)?, RangeString::EMPTY)
    } else if is(b"user") {
        (RangeType::User, 0, RangeString::truncated(required()?))
    } else {
        return Ok(None);
    };
    Ok(Some(range))
}

/// `text` without `prefix`, which is matched ASCII case-insensitively as by
/// tmux's `strncasecmp`.
fn strip_prefix_ignore_case<'a>(text: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then_some(rest)
}

/// The value `name` spells in `keywords`, matched ASCII case-insensitively.
fn keyword_value<T: Copy>(keywords: &[(T, &[u8])], name: &[u8]) -> Option<T> {
    keywords
        .iter()
        .find(|(_, keyword)| name.eq_ignore_ascii_case(keyword))
        .map(|&(value, _)| value)
}

/// The keyword for `value`, if it has one.
fn keyword_name<T: PartialEq>(keywords: &[(T, &'static [u8])], value: T) -> Option<&'static [u8]> {
    keywords
        .iter()
        .find(|(known, _)| *known == value)
        .map(|&(_, keyword)| keyword)
}

/// A decimal count in `0..=max`, read as tmux's `strtonum` reads it.
fn parse_count(digits: &[u8], max: u32) -> Result<u32, InvalidStyle> {
    let count = strtonum(digits, 0, i64::from(max)).map_err(|_| InvalidStyle)?;
    Ok(count as u32)
}

/// A `width=` or `pad=` count as tmux stores it: in an `int`, where counts above
/// `INT_MAX` turn negative and so read as unset.
fn stored_count(count: u32) -> Option<u32> {
    (count <= i32::MAX as u32).then_some(count)
}

/// `colour`, or the base's colour when it is `default`.
#[inline]
fn colour_or_base(colour: Colour, base: Colour) -> Colour {
    if colour == Colour::Default { base } else { colour }
}

impl Style {
    /// The text [`Style::parse`] reads back as this style (tmux `style_tostring`),
    /// or `default` when there is nothing to print. `links` holds the `link=` URIs.
    pub(crate) fn to_bytes(self, links: &StyleHyperlinkStore) -> Vec<u8> {
        let cell = &self.cell;
        let mut parts: Vec<Vec<u8>> = Vec::new();

        // Step 1: the status-line directives.
        let list_name = keyword_name(&LIST_KEYWORDS, self.list);
        if let Some(name) = list_name {
            parts.push([b"list=", name].concat());
        }
        if self.range_type != RangeType::None {
            let argument = self.range_argument;
            let range = match self.range_type {
                RangeType::Left => b"left".to_vec(),
                RangeType::Right => b"right".to_vec(),
                RangeType::Pane => format!("pane|%{argument}").into_bytes(),
                RangeType::Window => format!("window|{argument}").into_bytes(),
                RangeType::Session => format!("session|${argument}").into_bytes(),
                RangeType::User => [
                    b"user|",
                    self.range_string
                        .as_bytes(),
                ]
                .concat(),
                // tmux prints a control range with whatever name it last printed,
                // which can only be the list's.
                RangeType::Control | RangeType::None => list_name
                    .unwrap_or_default()
                    .to_vec(),
            };
            parts.push([b"range=".as_slice(), &range].concat());
        }
        if let Some(name) = keyword_name(&ALIGN_KEYWORDS, self.align) {
            parts.push([b"align=", name].concat());
        }
        if let Some(name) = keyword_name(&DEFAULT_TYPE_KEYWORDS, self.default_type) {
            parts.push(name.to_vec());
        }

        // Step 2: the colours and attributes.
        if self.fill != Colour::Default {
            parts.push(format!("fill={}", self.fill).into_bytes());
        }
        if self.dim != 0 {
            parts.push(format!("dim={}%", self.dim).into_bytes());
        }
        for (key, colour) in [("fg", cell.foreground), ("bg", cell.background), ("us", cell.underline_colour)] {
            if colour != Colour::Default {
                parts.push(format!("{key}={colour}").into_bytes());
            }
        }
        if !cell
            .attributes
            .is_empty()
        {
            parts.push(
                cell.attributes
                    .to_string()
                    .into_bytes(),
            );
        }

        // Step 3: the size and the hyperlink.
        if let Some(width) = self.width {
            let unit = if self.width_percentage { "%" } else { "" };
            parts.push(format!("width={width}{unit}").into_bytes());
        }
        if let Some(pad) = self.pad {
            parts.push(format!("pad={pad}").into_bytes());
        }
        if let Some(hyperlink) = self.hyperlink(links) {
            parts.push([b"link=", hyperlink.uri()].concat());
        }

        if parts.is_empty() {
            return b"default".to_vec();
        }
        parts.join(b",".as_slice())
    }

    /// The target of this style's `link=`, while `links` still holds it.
    pub(crate) fn hyperlink(&self, links: &StyleHyperlinkStore) -> Option<Rc<Hyperlink>> {
        links.resolve(self.link?)
    }
}

/// Adds the colours and attributes of the style option `name` to `cell` and
/// returns the style (tmux's default style when the option is not a valid
/// style). Without `formats`, the option is expanded without running jobs.
pub fn style_add(
    cell: &mut Cell,
    options: OptionView<'_>,
    name: &[u8],
    formats: Option<&mut FormatTree>,
) -> Style {
    let mut own_formats = if formats.is_none() {
        Some(FormatTree::new_no_jobs(options.core(), None, None, FormatTag::None, FormatFlags::NO_JOBS))
    } else {
        None
    };
    let style = match formats {
        Some(tree) => options.style(name, Some(tree)),
        None => options.style(name, own_formats.as_deref_mut()),
    };
    let style = style.unwrap_or_default();
    if style
        .cell
        .foreground
        != Colour::Default
    {
        cell.foreground = style
            .cell
            .foreground;
    }
    if style
        .cell
        .background
        != Colour::Default
    {
        cell.background = style
            .cell
            .background;
    }
    if style
        .cell
        .underline_colour
        != Colour::Default
    {
        cell.underline_colour = style
            .cell
            .underline_colour;
    }
    cell.attributes
        .insert(
            style
                .cell
                .attributes,
        );
    style
}
/// Reads a byte-named cursor colour option (`cursor-colour`, `prompt-cursor-colour`, ...);
/// an empty value leaves the colour [`Colour::Unset`].
pub(crate) fn style_cursor_colour_bytes(options: OptionView<'_>, name: &[u8]) -> Colour {
    let value = options.string(name);
    let mut style = Style::from(GRID_DEFAULT_CELL);
    let _ = style.parse_colour(GRID_DEFAULT_CELL, &value);
    style
        .cell
        .foreground
}
/// The scrollbar style a pane's `options` give (tmux
/// `style_set_scrollbar_style_from_option`): `pane-scrollbars-style` over its
/// default, with the width, padding and character a scrollbar needs.
pub(crate) fn pane_scrollbar_style(core: &CoreState, owner: OptionOwner) -> Style {
    let option_name = b"pane-scrollbars-style";

    // Step 1: the option's default, which must be a valid style.
    let (default, value) = core
        .options(owner)
        .with_entry(option_name, |entry| {
            let Some(entry) = entry else {
                crate::fatalx!("missing pane-scrollbars-style");
            };
            let default = entry
                .definition()
                .expect("pane-scrollbars-style has a schema entry")
                .default_text()
                .as_bytes();
            (default, entry.to_bytes(core.utf8(), None, false))
        });
    let default_text = FormatTree::new_with_defaults(core, None, None, None, None, None).expand(default);
    let mut style = Style::from(GRID_DEFAULT_CELL);
    if core
        .with_style_hyperlinks(|links| style.parse(links, GRID_DEFAULT_CELL, &default_text))
        .is_err()
    {
        crate::fatalx!("bad pane-scrollbars-style default");
    }

    // Step 2: the option's value over it; tmux reapplies the default over a
    // value that does not parse, ignoring the result as that parse succeeded.
    let expanded = FormatTree::new_with_defaults(core, None, None, None, None, None).expand(&value);
    if core
        .with_style_hyperlinks(|links| style.parse(links, GRID_DEFAULT_CELL, &expanded))
        .is_err()
    {
        let _ = core.with_style_hyperlinks(|links| style.parse(links, GRID_DEFAULT_CELL, &default_text));
    }

    // Step 3: what every scrollbar needs, whatever the option says.
    if style
        .width
        .is_none_or(|width| width < 1)
    {
        style.width = Some(PANE_SCROLLBARS_DEFAULT_WIDTH);
    }
    if style
        .pad
        .is_none()
    {
        style.pad = Some(PANE_SCROLLBARS_DEFAULT_PADDING);
    }
    style
        .cell
        .character = Utf8Char::from_byte(PANE_SCROLLBARS_CHARACTER);
    style
}
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Creates an isolated style registry through the production store constructor.
    pub(crate) fn style_links() -> StyleHyperlinkStore {
        StyleHyperlinkStore::with_store(Rc::new(RefCell::new(HyperlinkStore::new(Rc::default()))))
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::style_links;
    use super::*;
    use std::ffi::{CStr, CString};

    mod hyperlink_store {
        use super::*;

        /// Given isolated stores, when raw URI styles are parsed, then each store renders its own escaped target.
        #[test]
        fn isolated_stores_keep_raw_link_bytes() {
            // Given
            let first = style_links();
            let second = style_links();
            let mut first_style = Style::default();
            let mut second_style = Style::default();

            // When
            first_style
                .parse(&first, GRID_DEFAULT_CELL, b"link=first-\xff")
                .unwrap();
            second_style
                .parse(&second, GRID_DEFAULT_CELL, b"link=second-\xfe")
                .unwrap();

            // Then
            assert_eq!(first_style.to_bytes(&first), b"us=black,link=first-\\377");
            assert_eq!(second_style.to_bytes(&second), b"us=black,link=second-\\376");
        }
    }

    fn base_cell() -> Cell {
        Cell {
            foreground: Colour::Basic(AnsiColour::Blue),
            background: Colour::Palette(20),
            underline_colour: Colour::Default,
            ..Cell::ZEROED
        }
    }

    /// A cell with only default colours, so `style_tostring` prints nothing but
    /// what the parsed text added.
    fn plain_cell() -> Cell {
        Cell {
            foreground: Colour::Default,
            background: Colour::Default,
            underline_colour: Colour::Default,
            ..Cell::ZEROED
        }
    }

    /// `style_parse` over a style set from `base`: whether it was accepted, and
    /// the style afterwards.
    fn parse_on(base: Cell, text: &CStr) -> (bool, Style) {
        let mut sy = Style::from(base);
        let links = style_links();
        let accepted = sy
            .parse(&links, base, text.to_bytes())
            .is_ok();
        (accepted, sy)
    }

    fn parse_style(text: &CStr) -> (bool, Style) {
        parse_on(base_cell(), text)
    }

    fn parse(text: &CStr) -> Option<Style> {
        let (accepted, sy) = parse_style(text);
        accepted.then_some(sy)
    }

    fn parse_plain(text: &CStr) -> Option<Style> {
        let (accepted, sy) = parse_on(plain_cell(), text);
        accepted.then_some(sy)
    }

    /// Renders a style that carries no `link=`, which needs no role store.
    fn to_text(sy: Style) -> CString {
        CString::new(sy.to_bytes(&style_links())).expect("a style prints no NUL")
    }

    fn parse_colour(text: &CStr) -> Option<Style> {
        let mut sy = Style::default();
        sy.parse_colour(base_cell(), text.to_bytes())
            .is_ok()
            .then_some(sy)
    }

    mod option_application {
        use super::*;
        use crate::config::options::OptionDef;

        /// Given a coloured style, when colour parsing fails, then the base is restored before reporting failure.
        #[test]
        fn invalid_colour_restores_the_base_before_failing() {
            // Given
            let base = base_cell();
            let mut style = Style::default();
            style
                .cell
                .foreground = Colour::Rgb(1, 2, 3);

            // When
            let result = style.parse_colour(base, b"not-a-colour");

            // Then
            assert!(result.is_err(), "invalid colour was accepted");
            assert_eq!(style.cell, base, "failed parse retained the previous style");
        }

        /// Given a style option, when added, then default colours preserve the source and attributes merge.
        #[test]
        fn adding_preserves_default_colours_and_merges_attributes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.global_window_options()
                .borrow_mut()
                .set_default(&core, OptionDef::find(b"window-style").unwrap());
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-style", b"fg=red,bg=default,bright", false);
            let mut cell = Cell {
                background: Colour::Basic(AnsiColour::Blue),
                attributes: CellAttributes::ITALICS,
                ..GRID_DEFAULT_CELL
            };
            // When
            style_add(&mut cell, core.options(OptionOwner::GlobalWindow), b"window-style", None);
            // Then
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red));
            assert_eq!(cell.background, Colour::Basic(AnsiColour::Blue));
            assert_eq!(cell.attributes, CellAttributes::ITALICS | CellAttributes::BRIGHT);
        }

        /// Given an invalid style, when applied, then it falls back to the default style over a fresh cell.
        #[test]
        fn invalid_style_uses_default_cell_and_style() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.global_window_options()
                .borrow_mut()
                .set_default(&core, OptionDef::find(b"window-style").unwrap());
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-style", b"not-a-style", false);
            let mut cell = Cell::ZEROED;
            // When
            cell.apply_style(core.options(OptionOwner::GlobalWindow), b"window-style", None);
            // Then
            assert_eq!(
                cell.character
                    .as_bytes(),
                b" "
            );
            assert_eq!(cell.foreground, Colour::Default);
            assert_eq!(cell.background, Colour::Default);
            assert!(
                cell.attributes
                    .is_empty(),
                "attributes {:?}",
                cell.attributes
            );
        }
    }

    #[test]
    fn parses_cell_and_fill_colours() {
        let sy = parse(c"fg=red,bg=colour100,us=#123456,fill=brightred").expect("valid style");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Basic(AnsiColour::Red)
        );
        assert_eq!(
            sy.cell
                .background,
            Colour::Palette(100)
        );
        assert_eq!(
            sy.cell
                .underline_colour,
            Colour::Rgb(0x12, 0x34, 0x56)
        );
        assert_eq!(sy.fill, Colour::Bright(AnsiColour::Red));
        assert_eq!(to_text(sy).as_c_str(), c"fill=brightred,fg=red,bg=colour100,us=#123456");
    }

    #[test]
    fn default_means_the_base_colour_and_terminal_does_not() {
        let sy = parse(c"fg=default,bg=terminal").expect("valid style");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Basic(AnsiColour::Blue)
        );
        assert_eq!(
            sy.cell
                .background,
            Colour::Terminal
        );
        let sy = parse(c"fg=red default").expect("valid style");
        assert_eq!(
            (
                sy.cell
                    .foreground,
                sy.cell
                    .background
            ),
            (base_cell().foreground, base_cell().background)
        );
    }

    #[test]
    fn rejects_unknown_colours_and_keeps_the_style() {
        assert!(parse(c"fg=nosuchcolour").is_none());
        assert!(parse(c"fill=colour256").is_none());
        let (accepted, sy) = parse_style(c"bg=red,fg=bad");
        assert!(!accepted);
        assert_eq!(
            sy.cell
                .background,
            base_cell().background,
            "a failed parse restores the style"
        );
    }

    #[test]
    fn colour_options_can_be_empty() {
        let sy = parse_colour(c"").expect("empty is allowed");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Unset
        );

        let sy = parse_colour(c"brightgreen").expect("valid colour");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Bright(AnsiColour::Green)
        );
        assert_eq!(
            parse_colour(c"default").map(|sy| sy
                .cell
                .foreground),
            Some(base_cell().foreground)
        );
        assert_eq!(
            parse_colour(c"terminal").map(|sy| sy
                .cell
                .foreground),
            Some(Colour::Terminal)
        );
        assert!(parse_colour(c"none").is_none());
    }

    #[test]
    fn directive_keywords_set_their_fields() {
        let plain = |text: &CStr| parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
        for (text, align) in [
            (c"align=left", Align::Left),
            (c"align=centre", Align::Centre),
            (c"align=right", Align::Right),
            (c"ALIGN=Absolute-Centre", Align::AbsoluteCentre),
            (c"align=right noalign", Align::Default),
        ] {
            assert_eq!(plain(text).align, align, "{text:?}");
        }
        for (text, list) in [
            (c"list=on", List::On),
            (c"list=focus", List::Focus),
            (c"list=left-marker", List::LeftMarker),
            (c"list=right-marker", List::RightMarker),
            (c"list=on nolist", List::Off),
        ] {
            assert_eq!(plain(text).list, list, "{text:?}");
        }
        for (text, range_type, argument) in [
            (c"range=left", RangeType::Left, 0),
            (c"range=right", RangeType::Right, 0),
            (c"range=control|9", RangeType::Control, 9),
            (c"range=pane|%7", RangeType::Pane, 7),
            (c"range=window|3", RangeType::Window, 3),
            (c"range=session|$2", RangeType::Session, 2),
            (c"range=user|name", RangeType::User, 0),
            (c"range=window|3 norange", RangeType::None, 0),
        ] {
            let sy = plain(text);
            assert_eq!((sy.range_type, sy.range_argument), (range_type, argument), "{text:?}");
        }
        for (text, default_type) in [
            (c"push-default", DefaultType::Push),
            (c"pop-default", DefaultType::Pop),
            (c"set-default", DefaultType::Set),
        ] {
            assert_eq!(plain(text).default_type, default_type, "{text:?}");
        }
        assert!(plain(c"ignore").ignore);
        assert!(!plain(c"ignore noignore").ignore);
    }

    #[test]
    fn directives_print_as_they_parse() {
        for (text, printed) in [
            (c"", c"default"),
            (c"align=left", c"align=left"),
            (c"align=CENTRE", c"align=centre"),
            (c"align=right", c"align=right"),
            (c"align=absolute-centre", c"align=absolute-centre"),
            (c"list=on", c"list=on"),
            (c"list=focus", c"list=focus"),
            (c"list=left-marker", c"list=left-marker"),
            (c"list=right-marker", c"list=right-marker"),
            (c"range=left", c"range=left"),
            (c"range=right", c"range=right"),
            (c"range=pane|%7", c"range=pane|%7"),
            (c"range=window|3", c"range=window|3"),
            (c"range=session|$4294967295", c"range=session|$4294967295"),
            (c"range=user|name", c"range=user|name"),
            (c"push-default", c"push-default"),
            (c"pop-default", c"pop-default"),
            (c"set-default", c"set-default"),
            (c"dim=30", c"dim=30%"),
            (c"dim=100%", c"dim=100%"),
            (c"width=10", c"width=10"),
            (c"width=0", c"width=0"),
            (c"width=50%", c"width=50%"),
            (c"pad=0", c"pad=0"),
            (c"pad=3", c"pad=3"),
            (c"ignore", c"default"),
            (
                c"pad=1 width=2 fg=red dim=5 set-default align=right range=left list=on",
                c"list=on,range=left,align=right,set-default,dim=5%,fg=red,width=2,pad=1",
            ),
        ] {
            let sy = parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
            let first = to_text(sy);
            assert_eq!(first.as_c_str(), printed, "{text:?}");
            let again = parse_plain(&first).unwrap_or_else(|| panic!("{first:?} parses back"));
            assert_eq!(to_text(again), first, "{text:?} round trip");
        }
    }

    #[test]
    fn control_ranges_print_the_last_list_name() {
        // tmux reuses one name variable and a control range does not set it.
        assert_eq!(to_text(parse_plain(c"range=control|3").unwrap()).as_c_str(), c"range=");
        assert_eq!(
            to_text(parse_plain(c"list=focus range=control|3").unwrap()).as_c_str(),
            c"list=focus,range=focus"
        );
    }

    #[test]
    fn user_range_names_keep_fifteen_bytes() {
        let sy = parse_plain(c"range=user|abcdefghijklmnopqrstuvwxyz").expect("valid style");
        assert_eq!(
            sy.range_string
                .as_bytes(),
            b"abcdefghijklmno"
        );
        assert_eq!(to_text(sy).as_c_str(), c"range=user|abcdefghijklmno");
        assert_eq!(RangeString::truncated(b"fifteen bytes!!").as_bytes(), b"fifteen bytes!!");
        assert_eq!(RangeString::truncated(b""), RangeString::default());
        // Equality compares names only, whatever was cut to reach them.
        assert_eq!(RangeString::truncated(b"abcdefghijklmnoXYZ"), sy.range_string);
    }

    #[test]
    fn counts_beyond_a_c_int_read_as_unset() {
        let plain = |text: &CStr| parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
        assert_eq!(plain(c"width=2147483647").width, Some(2_147_483_647));
        assert_eq!(plain(c"width=2147483648").width, None);
        assert_eq!(plain(c"pad=4294967295").pad, None);
        assert_eq!(to_text(plain(c"width=4294967295 pad=4294967295")).as_c_str(), c"default");
    }

    #[test]
    fn hyperlink_directives_use_the_role_store() {
        let core = crate::app::core::test_support::test_core();
        let mut style = Style::from(plain_cell());
        core.with_style_hyperlinks(|links| {
            style
                .parse(links, plain_cell(), b"link=https://example.invalid/")
                .expect("valid hyperlink style")
        });

        assert!(
            style
                .link
                .is_some()
        );
        let text = core.with_style_hyperlinks(|links| style.to_bytes(links));
        assert_eq!(text, b"link=https://example.invalid/");
    }

    #[test]
    fn hyperlink_directives_keep_one_registry_and_put_order() {
        let core = crate::app::core::test_support::test_core();
        let mut first = Style::from(plain_cell());
        let mut second = Style::from(plain_cell());
        let mut repeated = Style::from(plain_cell());

        core.with_style_hyperlinks(|links| {
            first
                .parse(links, plain_cell(), b"link=https://one.invalid/")
                .unwrap();
            second
                .parse(links, plain_cell(), b"link=https://two.invalid/")
                .unwrap();
            repeated
                .parse(links, plain_cell(), b"link=https://one.invalid/")
                .unwrap();
        });

        assert_eq!(
            first
                .link
                .map(u32::from),
            Some(1)
        );
        assert_eq!(
            second
                .link
                .map(u32::from),
            Some(2)
        );
        assert_eq!(repeated.link, first.link);
    }

    #[test]
    fn rejects_malformed_directives_and_keeps_the_style() {
        for text in [
            c"align=middle",
            c"align=",
            c"list=off",
            c"range=pane|7",
            c"range=pane|%",
            c"range=pane|",
            c"range=session|2",
            c"range=control|10",
            c"range=control",
            c"range=left|1",
            c"range=user",
            c"range=window|x",
            c"dim=101",
            c"dim=-1",
            c"width=101%",
            c"width=%",
            c"width=4294967296",
            c"pad=x",
            c"nosuchattribute",
        ] {
            let (accepted, sy) = parse_on(plain_cell(), text);
            assert!(!accepted, "{text:?} is rejected");
            assert_eq!(to_text(sy).as_c_str(), c"default", "{text:?} leaves the style");
        }
        let (accepted, sy) = parse_on(plain_cell(), c"align=left,list=bogus");
        assert!(!accepted);
        assert_eq!(sy.align, Align::Default, "a failed parse undoes earlier directives");
    }

    #[test]
    fn style_from_a_cell_is_the_default_style_over_it() {
        let base = base_cell();
        let sy = Style::from(base);
        assert_eq!(sy.align, Align::Default);
        assert_eq!((sy.width, sy.pad), (None, None));
        assert_eq!(
            sy.cell
                .foreground,
            base.foreground
        );
        assert_eq!(to_text(Style::default()).as_c_str(), c"us=black");
    }

    // The byte parser replaced the C2Rust translation (`strcasecmp` chains over
    // a 256-byte copy) after a differential run: every directive of a keyword
    // corpus alone, upper-cased and around eight separators, directives at the
    // 255-byte limit, and 200,000 generated texts with random case, each over a
    // fresh and a busy style (405,802 calls, 89,380 accepted, 6,588 with a link;
    // identical acceptance and fields). These cases pin the rules that are
    // easiest to lose.
    #[test]
    fn parser_edge_cases() {
        let parsed = |text: &[u8]| {
            let mut sy = Style::from(plain_cell());
            let links = style_links();
            sy.parse(&links, plain_cell(), text)
                .ok()
                .map(|()| sy)
        };
        // After `no`, `link` and `attr` are case-sensitive; everything else is not.
        assert!(parsed(b"NOlink").is_some_and(|sy| {
            sy.link
                .is_none()
        }));
        assert!(parsed(b"noLINK").is_none());
        assert!(parsed(b"NOattr").is_some_and(|sy| {
            sy.cell
                .attributes
                == CellAttributes::NO_ATTRIBUTES
        }));
        assert!(parsed(b"nobold").is_some());
        // `?g=` needs `f` or `b` first, and a valid colour whatever the letter.
        assert!(parsed(b"xg=red").is_none());
        assert!(parsed(b"FG=Red").is_some_and(|sy| {
            sy.cell
                .foreground
                == Colour::Basic(AnsiColour::Red)
        }));
        // An unknown range kind is ignored; a `|` needs something after it.
        assert!(parsed(b"range=bogus|1").is_some_and(|sy| sy.range_type == RangeType::None));
        assert!(parsed(b"range=left|").is_none());
        assert!(parsed(b"range=user||").is_some_and(|sy| {
            sy.range_string
                .as_bytes()
                == b"|"
        }));
        // Only `list=` and `link=` take an empty value.
        assert!(parsed(b"list=").is_none());
        assert!(parsed(b"link=").is_some_and(|sy| {
            sy.link
                .is_none()
        }));
        assert!(parsed(b"dim=").is_none());
        assert!(parsed(b"dim=5%%").is_none());
        // A directive longer than 255 bytes is rejected whole.
        let user_range = |len: usize| [b"range=user|".as_slice(), &vec![b'u'; len - 11]].concat();
        assert!(parsed(&user_range(255)).is_some());
        assert!(parsed(&user_range(256)).is_none());
        // Spaces, commas and newlines separate directives, in any run; tabs do not.
        assert!(parsed(b" ,\nfg=red,,\n bg=blue ").is_some());
        assert!(parsed(b"fg=red\tbg=blue").is_none());
    }
}
