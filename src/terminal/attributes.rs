//! Cell attribute names (tmux `attributes.c`): the lists styles print and read.

use crate::terminal::grid::CellAttributes;
use core::fmt;

/// Every attribute a list can name, in the order tmux prints them.
const ATTRIBUTE_NAMES: [(&str, CellAttributes); 14] = [
    ("acs", CellAttributes::CHARSET),
    ("bright", CellAttributes::BRIGHT),
    ("dim", CellAttributes::DIM),
    ("underscore", CellAttributes::UNDERSCORE),
    ("blink", CellAttributes::BLINK),
    ("reverse", CellAttributes::REVERSE),
    ("hidden", CellAttributes::HIDDEN),
    ("italics", CellAttributes::ITALICS),
    ("strikethrough", CellAttributes::STRIKETHROUGH),
    ("double-underscore", CellAttributes::DOUBLE_UNDERSCORE),
    ("curly-underscore", CellAttributes::CURLY_UNDERSCORE),
    ("dotted-underscore", CellAttributes::DOTTED_UNDERSCORE),
    ("dashed-underscore", CellAttributes::DASHED_UNDERSCORE),
    ("overline", CellAttributes::OVERLINE),
];
/// Read as `bright`, never printed.
const BOLD: (&str, CellAttributes) = ("bold", CellAttributes::BRIGHT);
/// Printed last; only the style parser reads it back, as a directive.
const NO_ATTRIBUTES: (&str, CellAttributes) = ("noattr", CellAttributes::NO_ATTRIBUTES);

/// An attribute list that names something unknown or is malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidAttributes;

impl fmt::Display for CellAttributes {
    /// tmux's `attributes_tostring`: the names joined by commas, `none` for no
    /// attributes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("none");
        }
        let mut separator = "";
        for (name, attribute) in ATTRIBUTE_NAMES.iter().chain([&NO_ATTRIBUTES]) {
            if self.contains(*attribute) {
                write!(f, "{separator}{name}")?;
                separator = ",";
            }
        }
        Ok(())
    }
}

impl TryFrom<&[u8]> for CellAttributes {
    type Error = InvalidAttributes;

    /// tmux's `attributes_fromstring`: names separated by commas, spaces or
    /// `|`, matched ASCII case-insensitively, or `default`/`none` alone for no
    /// attributes. A separator may not start or end the list.
    fn try_from(list: &[u8]) -> Result<Self, InvalidAttributes> {
        let is_separator = |byte: &u8| b" ,|".contains(byte);
        let (Some(first), Some(last)) = (list.first(), list.last()) else {
            return Err(InvalidAttributes);
        };
        if is_separator(first) || is_separator(last) {
            return Err(InvalidAttributes);
        }
        if list.eq_ignore_ascii_case(b"default") || list.eq_ignore_ascii_case(b"none") {
            return Ok(Self::empty());
        }

        list.split(is_separator)
            .filter(|name| !name.is_empty())
            .try_fold(Self::empty(), |attributes, name| {
                let (_, attribute) = ATTRIBUTE_NAMES
                    .iter()
                    .chain([&BOLD])
                    .find(|(known, _)| name.eq_ignore_ascii_case(known.as_bytes()))
                    .ok_or(InvalidAttributes)?;
                Ok(attributes | *attribute)
            })
    }
}

// The trait impls replaced the C2Rust translation (`xsnprintf` over a static
// buffer, `strcspn`/`strncasecmp` loops) after a differential run: printing
// every combination of the 15 defined bits plus an unknown one, and parsing
// every name alone, upper-cased and around seven separators, plus 200,000
// generated lists with random case (200,529 lists; identical results). These
// cases pin each rule.
#[cfg(test)]
mod tests {
    use super::*;

    fn from_string(text: &[u8]) -> Option<CellAttributes> {
        CellAttributes::try_from(text).ok()
    }

    #[test]
    fn printed_attributes_parse_back() {
        // `noattr` is printed but, as in tmux, only the style parser accepts it.
        let named = CellAttributes::all().difference(CellAttributes::NO_ATTRIBUTES);
        for attribute in named.iter() {
            let text = attribute.to_string();
            assert_eq!(from_string(text.as_bytes()), Some(attribute), "{text:?}");
        }
        let combinations = [
            CellAttributes::BRIGHT | CellAttributes::UNDERSCORE,
            CellAttributes::CHARSET | CellAttributes::REVERSE | CellAttributes::OVERLINE,
            CellAttributes::ALL_UNDERSCORES,
            named,
        ];
        for attributes in combinations {
            let text = attributes.to_string();
            assert_eq!(from_string(text.as_bytes()), Some(attributes), "{text:?}");
        }

        assert_eq!(CellAttributes::empty().to_string(), "none");
        assert_eq!(
            (CellAttributes::BRIGHT | CellAttributes::NO_ATTRIBUTES).to_string(),
            "bright,noattr"
        );
        // Bits without a name print nothing, as tmux's empty `%s`s did.
        assert_eq!(CellAttributes::from_bits_retain(0x8000).to_string(), "");
    }

    #[test]
    fn names_and_separators() {
        assert_eq!(from_string(b"none"), Some(CellAttributes::empty()));
        assert_eq!(from_string(b"DEFAULT"), Some(CellAttributes::empty()));
        assert_eq!(from_string(b"bold"), Some(CellAttributes::BRIGHT));
        assert_eq!(
            from_string(b"acs|Dim italics"),
            Some(CellAttributes::CHARSET | CellAttributes::DIM | CellAttributes::ITALICS)
        );
        assert_eq!(
            from_string(b"BOLD,, |bright"),
            Some(CellAttributes::BRIGHT),
            "runs of separators between names"
        );
    }

    #[test]
    fn malformed_lists_are_rejected() {
        for text in [
            &b""[..],
            b",bright",
            b"bright,",
            b"bright,,unknown",
            b"noattr",
            b"none,dim",
            b"bright\tdim",
        ] {
            assert_eq!(from_string(text), None, "{text:?}");
        }
    }
}
