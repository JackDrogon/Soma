//! Cell attribute names (tmux `attributes.c`): the lists styles print and read.

use crate::terminal::grid::CellAttributes;
use core::fmt;

/// Style names, attributes and `capture-pane -D` names, in their shared tmux output order.
pub(crate) const ATTRIBUTE_NAMES: [(&str, CellAttributes, &str); 14] = [
    ("acs", CellAttributes::CHARSET, "CHARSET"),
    ("bright", CellAttributes::BRIGHT, "BRIGHT"),
    ("dim", CellAttributes::DIM, "DIM"),
    ("underscore", CellAttributes::UNDERSCORE, "UNDERSCORE"),
    ("blink", CellAttributes::BLINK, "BLINK"),
    ("reverse", CellAttributes::REVERSE, "REVERSE"),
    ("hidden", CellAttributes::HIDDEN, "HIDDEN"),
    ("italics", CellAttributes::ITALICS, "ITALICS"),
    ("strikethrough", CellAttributes::STRIKETHROUGH, "STRIKETHROUGH"),
    ("double-underscore", CellAttributes::DOUBLE_UNDERSCORE, "UNDERSCORE_2"),
    ("curly-underscore", CellAttributes::CURLY_UNDERSCORE, "UNDERSCORE_3"),
    ("dotted-underscore", CellAttributes::DOTTED_UNDERSCORE, "UNDERSCORE_4"),
    ("dashed-underscore", CellAttributes::DASHED_UNDERSCORE, "UNDERSCORE_5"),
    ("overline", CellAttributes::OVERLINE, "OVERLINE"),
];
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
        let names = ATTRIBUTE_NAMES
            .iter()
            .map(|&(name, attribute, _)| (name, attribute));
        for (name, attribute) in names.chain([("noattr", CellAttributes::NO_ATTRIBUTES)]) {
            if self.contains(attribute) {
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
                let names = ATTRIBUTE_NAMES
                    .iter()
                    .map(|&(name, attribute, _)| (name, attribute));
                let (_, attribute) = names
                    .chain([("bold", CellAttributes::BRIGHT)])
                    .find(|(known, _)| name.eq_ignore_ascii_case(known.as_bytes()))
                    .ok_or(InvalidAttributes)?;
                Ok(attributes | attribute)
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

    mod output_names {
        use super::*;

        /// Given every named bit, when style and grid diagnostics print, then their distinct spellings keep order.
        #[test]
        fn style_and_capture_names_keep_their_spellings_and_order() {
            // Given
            let attributes = CellAttributes::all().difference(CellAttributes::NO_ATTRIBUTES);
            // When / Then
            assert_eq!(
                attributes.to_string(),
                "acs,bright,dim,underscore,blink,reverse,hidden,italics,strikethrough,double-underscore,curly-underscore,dotted-underscore,dashed-underscore,overline"
            );
            assert_eq!(
                attributes.names(),
                "CHARSET,BRIGHT,DIM,UNDERSCORE,BLINK,REVERSE,HIDDEN,ITALICS,STRIKETHROUGH,UNDERSCORE_2,UNDERSCORE_3,UNDERSCORE_4,UNDERSCORE_5,OVERLINE"
            );
            assert_eq!(CellAttributes::empty().names(), "NONE", "empty diagnostics changed");
            assert_eq!(CellAttributes::NO_ATTRIBUTES.names(), "NONE", "style-only bit leaked into diagnostics");
            assert_eq!(
                (CellAttributes::CHARSET | CellAttributes::DOUBLE_UNDERSCORE).names(),
                "CHARSET,UNDERSCORE_2",
                "sparse diagnostic order changed"
            );
        }
    }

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
        assert_eq!((CellAttributes::BRIGHT | CellAttributes::NO_ATTRIBUTES).to_string(), "bright,noattr");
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
        for text in
            [&b""[..], b",bright", b"bright,", b"bright,,unknown", b"noattr", b"none,dim", b"bright\tdim"]
        {
            assert_eq!(from_string(text), None, "{text:?}");
        }
    }
}
