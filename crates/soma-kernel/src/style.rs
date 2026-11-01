use std::rc;

use soma_text::strtonum;
use soma_text::utf8::utf8_char::Utf8Char;

use crate::attributes::{CellAttributes, InvalidAttributes};
use crate::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
use crate::colour::colour::{AnsiColour, Colour, InvalidColour};
use crate::link::LinkId;

/// A retained hyperlink target, independent of subsequent registry mutations.
pub trait StyleLinkSnapshot {
    /// The escaped URI stored for this link.
    fn uri(&self) -> &[u8];
}

/// A shared snapshot exposes the URI of the link it shares; registries hand out `Rc`s of their own link type.
impl<T: StyleLinkSnapshot + ?Sized> StyleLinkSnapshot for rc::Rc<T> {
    fn uri(&self) -> &[u8] {
        T::uri(self)
    }
}

/// The role's style-link registry and synchronous parse diagnostics.
/// Failed parsing restores only the style, not earlier puts or their evictions.
pub trait StyleLinks {
    /// A shared target that can outlive registry mutation or release.
    type Snapshot: StyleLinkSnapshot;

    /// Stores or reuses a URI; an oversized escaped URI returns `None`.
    fn put(&self, uri: &[u8]) -> Option<LinkId>;

    /// Retains a target, or returns `None` for an absent or evicted ID.
    fn resolve(&self, id: LinkId) -> Option<Self::Snapshot>;

    /// Logs nonempty source text or a bounded directive at its parse point.
    fn trace_parse(&self, text: &[u8]);
}

/// Synchronous style-option lookup, with expansion and its lifetime owned by the caller.
pub trait StyleOptionRead {
    /// Returns the resolved style, or `None` for a missing, nonstyle or invalid value.
    fn read_style(&mut self, name: &[u8]) -> Option<Style>;
}

/// Where a style puts the text that follows in the status line (`align=`).
///
/// The discriminants are tmux's `enum style_align`: the format drawing and fuzzy
/// matching code index per-alignment tables with them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Align {
    /// Uses the drawing context's default placement without an explicit alignment.
    #[default]
    Default = 0,
    /// Places text at the left edge of the available region.
    Left = 1,
    /// Centres text in the space between left- and right-aligned segments.
    Centre = 2,
    /// Places text at the right edge of the available region.
    Right = 3,
    /// Centres text across the full region, independent of side segments.
    AbsoluteCentre = 4,
}

/// How a style changes the default colours of the text that follows.
/// Mirrors tmux's `enum style_default_type`; drawing consumes this directive.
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

/// What the text that follows is to a status-line list (`list=`).
/// Mirrors tmux's `enum style_list`; `Off` disables list membership.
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
    /// Marks text as the left status range for mouse bindings.
    Left = 1,
    /// Marks text as the right status range for mouse bindings.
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

/// One half-open mouse-sensitive span in a rendered status line.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleRange {
    /// Mouse target category assigned by the style that produced this span.
    pub range_type: RangeType,
    /// Target ID, window index or control number interpreted according to `range_type`.
    pub range_argument: u32,
    /// Retained name for a user-defined range; unused by other range categories.
    pub range_string: RangeString,
    /// First included column in the rendered line, measured in terminal cells.
    pub start: u32,
    /// First excluded column in the rendered line, measured in terminal cells.
    pub end: u32,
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

    /// Borrows the retained raw name bytes, excluding zero-filled capacity and any terminator.
    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// Rejection of a directive's length, syntax, colour, attribute or count.
/// [`Style::parse`] restores the style before returning this error.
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

/// A parsed style (tmux `struct style`): the cell text is drawn with, plus the
/// status-line directives `#[...]` can carry (alignment, lists, ranges, fill,
/// width and padding, default-colour changes, a hyperlink).
///
/// [`Default`] is tmux's default style, the starting point of `From<Cell>`.
/// The value is copied independently of the role's hyperlink registry; `link`
/// is only an ID to resolve through that registry.
#[derive(Copy, Clone)]
pub struct Style {
    /// Character cell supplying the colours, attributes and flags used to draw text.
    pub cell: Cell,
    /// `ignore`: `#[...]` in the text that follows is drawn literally.
    pub ignore: bool,
    /// `dim=N%`: how far to fade the colours towards the background, 0 to 100.
    pub dim: u32,
    /// Background colour used to fill otherwise unused cells in the drawing region.
    pub fill: Colour,
    /// Placement of subsequent text within the drawing region.
    pub align: Align,
    /// Membership or marker role of subsequent text in a status-line list.
    pub list: List,
    /// Mouse target category attached to subsequent text.
    pub range_type: RangeType,
    /// The pane, window or session id, or control number, of the range.
    pub range_argument: u32,
    /// The name of a `user|` range.
    pub range_string: RangeString,
    /// `width=N` cells, or `N%` of the available width with `width_percentage`;
    /// `None` leaves the width to whoever draws the style.
    pub width: Option<u32>,
    /// Interprets `width` as a percentage of available columns rather than a cell count.
    pub width_percentage: bool,
    /// `pad=N` cells; `None` leaves the padding to whoever draws the style.
    pub pad: Option<u32>,
    /// Directive controlling how drawing updates or restores its default colours.
    pub default_type: DefaultType,
    /// Non-owning hyperlink ID, resolved through the role's style-link registry.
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
    /// the layout arithmetic uses. Scrollbar option resolution always sets it; 0 is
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
    /// Full-style failure restores this style but keeps hyperlink store effects;
    /// colour-only failure leaves the default base installed by `parse_colour`.
    pub fn parse_option<L: StyleLinks>(
        &mut self,
        links: &L,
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

    /// Port of `style_parse_colour()`: resets to `base` before reading the colour.
    /// Empty text leaves the foreground unset; invalid text returns an error with
    /// the reset base retained, and `default` selects the base foreground.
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

    /// Port of `style_parse()`: adds directives to this initialized style in order.
    /// Uses `base` for defaults and logs nonempty text and each bounded directive.
    /// Failure restores this style, but does not undo earlier hyperlink store puts.
    pub fn parse<L: StyleLinks>(&mut self, links: &L, base: Cell, text: &[u8]) -> Result<(), InvalidStyle> {
        let saved = *self;
        if !text.is_empty() {
            links.trace_parse(text);
        }
        for directive in text.split(|byte| DIRECTIVE_SEPARATORS.contains(byte)) {
            if !directive.is_empty()
                && let Err(error) = self.apply_directive(links, &base, directive)
            {
                *self = saved;
                return Err(error);
            }
        }
        Ok(())
    }

    /// Applies one directive from `style_parse()` to this initialized style.
    /// Checks preserve tmux's precedence: exact `no...` keywords precede the `no`
    /// attribute prefix, and attribute fallback is last. Invalid input returns an
    /// error; the caller restores the style, not the store mutations from `link=`.
    ///
    /// # Errors
    /// Returns `InvalidStyle` for an oversized directive or invalid syntax/value, after any preceding effects.
    fn apply_directive<L: StyleLinks>(
        &mut self,
        links: &L,
        base: &Cell,
        directive: &[u8],
    ) -> Result<(), InvalidStyle> {
        // Step 1: enforce the C scratch-buffer bound before logging this individual directive.
        if directive.len() > MAX_DIRECTIVE_LEN {
            return Err(InvalidStyle);
        }
        links.trace_parse(directive);
        let is = |keyword: &[u8]| directive.eq_ignore_ascii_case(keyword);
        // tmux takes `list=` and `link=` with an empty value; every other `key=`
        // needs one, or the directive is read as something else.
        let value = |key: &[u8]| strip_prefix_ignore_case(directive, key);
        let non_empty_value = |key: &[u8]| value(key).filter(|found| !found.is_empty());

        // Step 2: restore only the base cell defaults; status-line directives survive an explicit `default`.
        if is(b"default") {
            self.apply_base_defaults(base);
            return Ok(());
        }

        // Step 3: resolve exact directives before prefixes and attribute fallback to preserve parse precedence.
        let cell = &mut self.cell;
        if is(b"ignore") {
            self.ignore = true;
        } else if is(b"noignore") {
            self.ignore = false;
        } else if let Some(default_type) = keyword_value(&DEFAULT_TYPE_KEYWORDS, directive) {
            self.default_type = default_type;
        } else if is(b"nolist") {
            self.list = List::Off;
        } else if let Some(name) = value(b"list=") {
            self.list = keyword_value(&LIST_KEYWORDS, name).ok_or(InvalidStyle)?;
        } else if is(b"norange") {
            (self.range_type, self.range_argument, self.range_string) = (RangeType::None, 0, RangeString::EMPTY);
        } else if let Some(range) = non_empty_value(b"range=") {
            let Some(parsed) = parse_range(range)? else {
                return Ok(());
            };
            (self.range_type, self.range_argument, self.range_string) = parsed;
        } else if is(b"noalign") {
            self.align = Align::Default;
        } else if let Some(name) = non_empty_value(b"align=") {
            self.align = keyword_value(&ALIGN_KEYWORDS, name).ok_or(InvalidStyle)?;
        } else if let Some(colour) = non_empty_value(b"fill=") {
            self.fill = Colour::try_from(colour)?;
        } else if let Some(percent) = non_empty_value(b"dim=") {
            self.dim = parse_count(
                percent
                    .strip_suffix(b"%")
                    .unwrap_or(percent),
                100,
            )?;
        } else if directive.len() > 3 && directive[1..3].eq_ignore_ascii_case(b"g=") {
            // `fg=` or `bg=`: as in tmux, the colour is read before the key's letter.
            let colour = Colour::try_from(&directive[3..])?;
            match directive[0] {
                b'f' | b'F' => cell.foreground = colour_or_base(colour, base.foreground),
                b'b' | b'B' => cell.background = colour_or_base(colour, base.background),
                _ => return Err(InvalidStyle),
            }
        } else if let Some(colour) = non_empty_value(b"us=") {
            cell.underline_colour = colour_or_base(Colour::try_from(colour)?, base.underline_colour);
        } else if is(b"none") {
            cell.attributes = CellAttributes::empty();
        } else if let Some(name) = non_empty_value(b"no") {
            return self.apply_negated_attribute(name);
        } else if let Some(width) = non_empty_value(b"width=") {
            if let Some(percent) = width.strip_suffix(b"%") {
                self.width = Some(parse_count(percent, 100)?);
                self.width_percentage = true;
            } else {
                self.width = stored_count(parse_count(width, u32::MAX)?);
                self.width_percentage = false;
            }
        } else if let Some(pad) = non_empty_value(b"pad=") {
            self.pad = stored_count(parse_count(pad, u32::MAX)?);
        } else if let Some(uri) = value(b"link=") {
            self.link = if uri.is_empty() { None } else { links.put(uri) };
        } else {
            cell.attributes
                .insert(CellAttributes::try_from(directive)?);
        }
        Ok(())
    }

    /// Applies `style_parse()`'s `default` directive without replacing the character or status-line controls.
    /// The style hyperlink is cleared, while the base cell's own link field is deliberately not copied.
    fn apply_base_defaults(&mut self, base: &Cell) {
        let cell = &mut self.cell;
        cell.foreground = base.foreground;
        cell.background = base.background;
        cell.underline_colour = base.underline_colour;
        cell.attributes = base.attributes;
        cell.flags = base.flags;
        self.link = None;
    }

    /// Applies the `no` suffix in `style_parse()` after exact keywords have won.
    /// Only lowercase `link` and `attr` select their special mutations; other
    /// suffixes remove parsed attribute bits, rejecting invalid names unchanged.
    fn apply_negated_attribute(&mut self, name: &[u8]) -> Result<(), InvalidStyle> {
        let attributes = &mut self
            .cell
            .attributes;
        match name {
            b"link" => self.link = None,
            b"attr" => attributes.insert(CellAttributes::NO_ATTRIBUTES),
            name => attributes.remove(CellAttributes::try_from(name)?),
        }
        Ok(())
    }

    /// The text [`Style::parse`] reads back as this style (tmux `style_tostring`),
    /// or `default` when there is nothing to print. `links` holds the `link=` URIs.
    /// Omits default-valued directives and evicted links in tmux's print order;
    /// a control range keeps tmux's last-list-name quirk rather than round-tripping.
    pub fn to_bytes<L: StyleLinks>(self, links: &L) -> Vec<u8> {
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
    pub fn hyperlink<L: StyleLinks>(&self, links: &L) -> Option<L::Snapshot> {
        links.resolve(self.link?)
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

/// The type, argument and name a `range=` value sets; `None` for a kind tmux
/// does not know, which it ignores.
/// Mirrors `style_parse()`'s range branch: malformed separators, missing or
/// forbidden arguments, invalid markers and out-of-range counts are rejected.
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
/// Rejects malformed text and values outside the inclusive bounds.
fn parse_count(digits: &[u8], max: u32) -> Result<u32, InvalidStyle> {
    let count = strtonum::strtonum(digits, 0, i64::from(max)).map_err(|_| InvalidStyle)?;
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

/// Adds the colours and attributes of the style option `name` to `cell` and
/// returns the style (tmux's default style when the option is not a valid
/// style). The reader controls expansion and resource release.
pub fn style_add<R: StyleOptionRead>(cell: &mut Cell, reader: &mut R, name: &[u8]) -> Style {
    let style = reader
        .read_style(name)
        .unwrap_or_default();
    merge_style(cell, style)
}

/// Preserves default-valued source colours, unions attributes and returns the supplied style.
pub fn merge_style(cell: &mut Cell, style: Style) -> Style {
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
#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::*;
    use crate::test_fixtures::style_links;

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
    fn parse_on(base: Cell, text: &[u8]) -> (bool, Style) {
        let mut sy = Style::from(base);
        let links = style_links();
        let accepted = sy
            .parse(&links, base, text)
            .is_ok();
        (accepted, sy)
    }

    fn parse_style(text: &[u8]) -> (bool, Style) {
        parse_on(base_cell(), text)
    }

    fn parse(text: &[u8]) -> Option<Style> {
        let (accepted, sy) = parse_style(text);
        accepted.then_some(sy)
    }

    fn parse_plain(text: &[u8]) -> Option<Style> {
        let (accepted, sy) = parse_on(plain_cell(), text);
        accepted.then_some(sy)
    }

    /// Renders a style that carries no `link=`, which needs no role store.
    fn to_text(sy: Style) -> BString {
        sy.to_bytes(&style_links())
            .into()
    }

    fn parse_colour(text: &[u8]) -> Option<Style> {
        let mut sy = Style::default();
        sy.parse_colour(base_cell(), text)
            .is_ok()
            .then_some(sy)
    }

    mod option_application {
        use super::*;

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

        #[test]
        fn reader_merges_once_and_retains_its_lifetime_until_caller_drop() {
            use std::cell::RefCell;
            use std::rc::Rc;

            struct Reader {
                style: Option<Style>,
                events: Rc<RefCell<Vec<&'static str>>>,
            }

            impl StyleOptionRead for Reader {
                fn read_style(&mut self, name: &[u8]) -> Option<Style> {
                    assert_eq!(name, b"style");
                    self.events
                        .borrow_mut()
                        .push("read");
                    self.style
                }
            }

            impl Drop for Reader {
                fn drop(&mut self) {
                    self.events
                        .borrow_mut()
                        .push("drop");
                }
            }

            let events = Rc::new(RefCell::new(Vec::new()));
            let mut reader = Reader {
                style: Some(Style::from(Cell {
                    foreground: Colour::Basic(AnsiColour::Red),
                    background: Colour::Default,
                    underline_colour: Colour::Default,
                    attributes: CellAttributes::BRIGHT,
                    ..GRID_DEFAULT_CELL
                })),
                events: Rc::clone(&events),
            };
            let mut cell = base_cell();
            cell.attributes = CellAttributes::ITALICS;
            let style = style_add(&mut cell, &mut reader, b"style");
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red));
            assert_eq!(cell.background, base_cell().background);
            assert_eq!(cell.underline_colour, base_cell().underline_colour);
            assert_eq!(cell.attributes, CellAttributes::ITALICS | CellAttributes::BRIGHT);
            assert_eq!(
                style
                    .cell
                    .foreground,
                Colour::Basic(AnsiColour::Red)
            );
            assert_eq!(
                events
                    .borrow()
                    .as_slice(),
                ["read"]
            );
            drop(reader);
            assert_eq!(
                events
                    .borrow()
                    .as_slice(),
                ["read", "drop"]
            );

            let mut reader = Reader {
                style: None,
                events,
            };
            let style = style_add(&mut cell, &mut reader, b"style");
            assert_eq!(style.cell, Style::default().cell);
            assert_eq!(cell.foreground, Colour::Basic(AnsiColour::Red));
            assert_eq!(cell.background, base_cell().background);
            assert_eq!(cell.underline_colour, Colour::Basic(AnsiColour::Black));
            assert_eq!(cell.attributes, CellAttributes::ITALICS | CellAttributes::BRIGHT);
        }
    }

    #[test]
    fn parses_cell_and_fill_colours() {
        let sy = parse(b"fg=red,bg=colour100,us=#123456,fill=brightred").expect("valid style");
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
        assert_eq!(to_text(sy).as_slice(), b"fill=brightred,fg=red,bg=colour100,us=#123456");
    }

    #[test]
    fn default_means_the_base_colour_and_terminal_does_not() {
        let sy = parse(b"fg=default,bg=terminal").expect("valid style");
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
        let sy = parse(b"fg=red default").expect("valid style");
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
        assert!(parse(b"fg=nosuchcolour").is_none());
        assert!(parse(b"fill=colour256").is_none());
        let (accepted, sy) = parse_style(b"bg=red,fg=bad");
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
        let sy = parse_colour(b"").expect("empty is allowed");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Unset
        );

        let sy = parse_colour(b"brightgreen").expect("valid colour");
        assert_eq!(
            sy.cell
                .foreground,
            Colour::Bright(AnsiColour::Green)
        );
        assert_eq!(
            parse_colour(b"default").map(|sy| sy
                .cell
                .foreground),
            Some(base_cell().foreground)
        );
        assert_eq!(
            parse_colour(b"terminal").map(|sy| sy
                .cell
                .foreground),
            Some(Colour::Terminal)
        );
        assert!(parse_colour(b"none").is_none());
    }

    #[test]
    fn directive_keywords_set_their_fields() {
        let plain = |text: &[u8]| parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
        for (text, align) in [
            (b"align=left".as_slice(), Align::Left),
            (b"align=centre", Align::Centre),
            (b"align=right", Align::Right),
            (b"ALIGN=Absolute-Centre", Align::AbsoluteCentre),
            (b"align=right noalign", Align::Default),
        ] {
            assert_eq!(plain(text).align, align, "{text:?}");
        }
        for (text, list) in [
            (b"list=on".as_slice(), List::On),
            (b"list=focus", List::Focus),
            (b"list=left-marker", List::LeftMarker),
            (b"list=right-marker", List::RightMarker),
            (b"list=on nolist", List::Off),
        ] {
            assert_eq!(plain(text).list, list, "{text:?}");
        }
        for (text, range_type, argument) in [
            (b"range=left".as_slice(), RangeType::Left, 0),
            (b"range=right", RangeType::Right, 0),
            (b"range=control|9", RangeType::Control, 9),
            (b"range=pane|%7", RangeType::Pane, 7),
            (b"range=window|3", RangeType::Window, 3),
            (b"range=session|$2", RangeType::Session, 2),
            (b"range=user|name", RangeType::User, 0),
            (b"range=window|3 norange", RangeType::None, 0),
        ] {
            let sy = plain(text);
            assert_eq!((sy.range_type, sy.range_argument), (range_type, argument), "{text:?}");
        }
        for (text, default_type) in [
            (b"push-default".as_slice(), DefaultType::Push),
            (b"pop-default", DefaultType::Pop),
            (b"set-default", DefaultType::Set),
        ] {
            assert_eq!(plain(text).default_type, default_type, "{text:?}");
        }
        assert!(plain(b"ignore").ignore);
        assert!(!plain(b"ignore noignore").ignore);
    }

    #[test]
    fn directives_print_as_they_parse() {
        for (text, printed) in [
            (b"".as_slice(), b"default".as_slice()),
            (b"align=left", b"align=left"),
            (b"align=CENTRE", b"align=centre"),
            (b"align=right", b"align=right"),
            (b"align=absolute-centre", b"align=absolute-centre"),
            (b"list=on", b"list=on"),
            (b"list=focus", b"list=focus"),
            (b"list=left-marker", b"list=left-marker"),
            (b"list=right-marker", b"list=right-marker"),
            (b"range=left", b"range=left"),
            (b"range=right", b"range=right"),
            (b"range=pane|%7", b"range=pane|%7"),
            (b"range=window|3", b"range=window|3"),
            (b"range=session|$4294967295", b"range=session|$4294967295"),
            (b"range=user|name", b"range=user|name"),
            (b"push-default", b"push-default"),
            (b"pop-default", b"pop-default"),
            (b"set-default", b"set-default"),
            (b"dim=30", b"dim=30%"),
            (b"dim=100%", b"dim=100%"),
            (b"width=10", b"width=10"),
            (b"width=0", b"width=0"),
            (b"width=50%", b"width=50%"),
            (b"pad=0", b"pad=0"),
            (b"pad=3", b"pad=3"),
            (b"ignore", b"default"),
            (
                b"pad=1 width=2 fg=red dim=5 set-default align=right range=left list=on",
                b"list=on,range=left,align=right,set-default,dim=5%,fg=red,width=2,pad=1",
            ),
        ] {
            let sy = parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
            let first = to_text(sy);
            assert_eq!(first.as_slice(), printed, "{text:?}");
            let again = parse_plain(&first).unwrap_or_else(|| panic!("{first:?} parses back"));
            assert_eq!(to_text(again), first, "{text:?} round trip");
        }
    }

    #[test]
    fn control_ranges_print_the_last_list_name() {
        // tmux reuses one name variable and a control range does not set it.
        assert_eq!(to_text(parse_plain(b"range=control|3").unwrap()).as_slice(), b"range=");
        assert_eq!(
            to_text(parse_plain(b"list=focus range=control|3").unwrap()).as_slice(),
            b"list=focus,range=focus"
        );
    }

    #[test]
    fn user_range_names_keep_fifteen_bytes() {
        let sy = parse_plain(b"range=user|abcdefghijklmnopqrstuvwxyz").expect("valid style");
        assert_eq!(
            sy.range_string
                .as_bytes(),
            b"abcdefghijklmno"
        );
        assert_eq!(to_text(sy).as_slice(), b"range=user|abcdefghijklmno");
        assert_eq!(RangeString::truncated(b"fifteen bytes!!").as_bytes(), b"fifteen bytes!!");
        assert_eq!(RangeString::truncated(b""), RangeString::default());
        // Equality compares names only, whatever was cut to reach them.
        assert_eq!(RangeString::truncated(b"abcdefghijklmnoXYZ"), sy.range_string);
    }

    #[test]
    fn counts_beyond_a_c_int_read_as_unset() {
        let plain = |text: &[u8]| parse_plain(text).unwrap_or_else(|| panic!("{text:?} is valid"));
        assert_eq!(plain(b"width=2147483647").width, Some(2_147_483_647));
        assert_eq!(plain(b"width=2147483648").width, None);
        assert_eq!(plain(b"pad=4294967295").pad, None);
        assert_eq!(to_text(plain(b"width=4294967295 pad=4294967295")).as_slice(), b"default");
    }

    /// Given a busy style, when later directives fail, then every style field is
    /// restored while hyperlink puts keep their IDs, reuse and insertion order.
    #[test]
    fn failed_parse_restores_all_fields_but_keeps_hyperlink_puts() {
        let links = style_links();
        let mut style = Style::from(plain_cell());
        style.parse(
            &links,
            plain_cell(),
            b"bright,dim=80,fill=blue,align=right,list=focus,range=window|3,width=10,pad=4,push-default,link=saved",
        ).unwrap();
        let saved = style;

        let result = style.parse(
            &links,
            base_cell(),
            b"default,ignore,dim=25,fill=red,align=left,list=on,range=user|changed,width=25%,pad=2,pop-default,link=kept,bogus",
        );

        assert_eq!(result, Err(InvalidStyle));
        assert_eq!(style.cell, saved.cell);
        assert_eq!(
            (style.ignore, style.dim, style.fill, style.align, style.list),
            (saved.ignore, saved.dim, saved.fill, saved.align, saved.list),
        );
        assert_eq!(
            (
                style.range_type,
                style.range_argument,
                style.range_string,
                style.width,
                style.width_percentage,
                style.pad,
                style.default_type,
                style.link
            ),
            (
                saved.range_type,
                saved.range_argument,
                saved.range_string,
                saved.width,
                saved.width_percentage,
                saved.pad,
                saved.default_type,
                saved.link
            ),
        );
        assert_eq!(
            u32::from(
                links
                    .put(b"kept")
                    .unwrap()
            ),
            2,
            "the failed parse's put remains reusable"
        );
        let mut next = Style::from(plain_cell());
        next.parse(&links, plain_cell(), b"link=next")
            .unwrap();
        assert_eq!(
            next.link
                .map(u32::from),
            Some(3),
            "rollback does not rewind insertion order"
        );
        assert_eq!(style.to_bytes(&links), saved.to_bytes(&links));
    }

    #[test]
    fn parse_traces_keep_source_and_bounded_directive_order() {
        let links = style_links();
        let mut style = Style::default();
        style
            .parse(&links, plain_cell(), b"")
            .unwrap();
        assert!(
            links
                .traces()
                .is_empty()
        );

        let text = b" ,\nlink=kept,,\nfg=red,bogus ";
        assert_eq!(style.parse(&links, plain_cell(), text), Err(InvalidStyle));
        let oversized = vec![b'x'; 256];
        assert_eq!(style.parse(&links, plain_cell(), &oversized), Err(InvalidStyle));
        assert_eq!(
            links
                .traces()
                .as_slice(),
            [text.as_slice(), b"link=kept", b"fg=red", b"bogus", oversized.as_slice()]
        );
    }

    #[test]
    fn rejects_malformed_directives_and_keeps_the_style() {
        for text in [
            b"align=middle".as_slice(),
            b"align=",
            b"list=off",
            b"range=pane|7",
            b"range=pane|%",
            b"range=pane|",
            b"range=session|2",
            b"range=control|10",
            b"range=control",
            b"range=left|1",
            b"range=user",
            b"range=window|x",
            b"dim=101",
            b"dim=-1",
            b"width=101%",
            b"width=%",
            b"width=4294967296",
            b"pad=x",
            b"nosuchattribute",
        ] {
            let (accepted, sy) = parse_on(plain_cell(), text);
            assert!(!accepted, "{text:?} is rejected");
            assert_eq!(to_text(sy).as_slice(), b"default", "{text:?} leaves the style");
        }
        let (accepted, sy) = parse_on(plain_cell(), b"align=left,list=bogus");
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
        assert_eq!(to_text(Style::default()).as_slice(), b"us=black");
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
