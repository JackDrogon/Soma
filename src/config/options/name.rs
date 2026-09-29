use super::error::OptionMatchError;
use super::owner::OptionView;
use super::value::ArrayKey;
use crate::config::options::{OPTIONS_TABLE, OptionDef};
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

/// A parsed option name and its optional canonical array key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OptionName {
    pub(crate) name: BString,
    pub(crate) key: Option<BString>,
}

impl OptionName {
    /// Splits `name[key]`, canonicalising a numeric array key.
    pub fn parse(text: &[u8]) -> Option<Self> {
        let text = c_string_bytes(text);
        if text.is_empty() {
            return None;
        }
        let Some(open) = text
            .iter()
            .position(|&byte| byte == b'[')
        else {
            return Some(Self {
                name: BString::from(text),
                key: None,
            });
        };
        // The key runs to the first `]`, which has to end the text.
        let inside = &text[open + 1..];
        let close = inside
            .iter()
            .position(|&byte| byte == b']')?;
        if close == 0 || close + 1 != inside.len() {
            return None;
        }
        let key = ArrayKey::try_from(&inside[..close]).ok()?;
        Some(Self {
            name: BString::from(&text[..open]),
            key: Some(BString::from(&key)),
        })
    }

    /// Resolves an exact name, accepted old name, or unique prefix to its full name.
    pub fn resolve(text: &[u8]) -> Result<Self, OptionMatchError> {
        let mut parsed = Self::parse(text).ok_or(OptionMatchError::Unknown)?;
        if Self::is_user(&parsed.name) {
            return Ok(parsed);
        }
        let name = OptionDef::canonical_name(&parsed.name);
        let mut found: Option<&OptionDef> = None;
        for definition in OPTIONS_TABLE {
            if definition
                .name
                .as_bytes()
                == name
            {
                found = Some(definition);
                break;
            }
            if definition
                .name
                .as_bytes()
                .starts_with(name)
            {
                if found.is_some() {
                    return Err(OptionMatchError::Ambiguous);
                }
                found = Some(definition);
            }
        }
        let definition = found.ok_or(OptionMatchError::Unknown)?;
        parsed.name = BString::from(definition.name);
        Ok(parsed)
    }

    /// Whether a name denotes a user option without a schema entry.
    #[inline]
    pub fn is_user(name: &[u8]) -> bool {
        name.first() == Some(&b'@')
    }
}

impl OptionView<'_> {
    /// Finds parsed option text and lends the matching entry only during `read`.
    pub(crate) fn find_text<R>(
        self,
        text: &[u8],
        only: bool,
        read: impl FnOnce(Option<(&super::entry::OptionEntry, Option<BString>)>) -> R,
    ) -> R {
        let Some(name) = OptionName::parse(text) else {
            return read(None);
        };
        self.find_option_name(name, only, read)
    }

    /// Resolves option text and lends the matching entry only during `read`.
    pub(crate) fn resolve_text<R>(
        self,
        text: &[u8],
        only: bool,
        read: impl FnOnce(Option<(&super::entry::OptionEntry, Option<BString>)>) -> R,
    ) -> Result<R, OptionMatchError> {
        let name = OptionName::resolve(text)?;
        Ok(self.find_option_name(name, only, read))
    }

    fn find_option_name<R>(
        self,
        name: OptionName,
        only: bool,
        read: impl FnOnce(Option<(&super::entry::OptionEntry, Option<BString>)>) -> R,
    ) -> R {
        let OptionName {
            name,
            key,
        } = name;
        if only {
            self.with_local_entry(&name, |entry| read(entry.map(|entry| (entry, key))))
        } else {
            self.with_entry(&name, |entry| read(entry.map(|entry| (entry, key))))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};

    use super::*;

    fn parsed(text: &CStr) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        OptionName::parse(text.to_bytes()).map(|parsed| {
            (
                parsed
                    .name
                    .as_slice()
                    .to_vec(),
                parsed
                    .key
                    .map(|key| {
                        key.as_slice()
                            .to_vec()
                    }),
            )
        })
    }

    #[test]
    fn names_and_keys_split_like_c() {
        assert_eq!(parsed(c"status"), Some((b"status".to_vec(), None)));
        assert_eq!(parsed(c"pane-colours[007]"), Some((b"pane-colours".to_vec(), Some(b"7".to_vec()))));
        assert_eq!(
            parsed(c"update-environment[DISPLAY]"),
            Some((b"update-environment".to_vec(), Some(b"DISPLAY".to_vec())))
        );
        // A key right after `[` names an empty option, which matching refuses later.
        assert_eq!(parsed(c"[0]"), Some((Vec::new(), Some(b"0".to_vec()))));
        for malformed in [c"", c"a[]", c"a[1", c"a[1]x", c"a[1]]", c"a[99999999999]"] {
            assert_eq!(parsed(malformed), None, "{malformed:?}");
        }
        // The key runs to the first `]`, so a `[` inside it is part of the name.
        assert_eq!(parsed(c"a[b[c]"), Some((b"a".to_vec(), Some(b"b[c".to_vec()))));
        let raw = CString::new(vec![b'@', 0xff, b'[', 0xfe, b']']).unwrap();
        assert_eq!(parsed(&raw), Some((vec![b'@', 0xff], Some(vec![0xfe]))));
    }

    #[test]
    fn matching_prefers_exact_then_unique_prefix() {
        let name = |text: &CStr| {
            OptionName::resolve(text.to_bytes()).map(|resolved| {
                (
                    resolved
                        .name
                        .as_slice()
                        .to_vec(),
                    resolved.key,
                )
            })
        };
        assert_eq!(name(c"status"), Ok((b"status".to_vec(), None)));
        assert_eq!(name(c"pane-colors[2]"), Ok((b"pane-colours".to_vec(), Some(BString::from(&b"2"[..])))));
        assert_eq!(name(c"automatic-rename-f"), Ok((b"automatic-rename-format".to_vec(), None)));
        assert_eq!(name(c"automatic-ren"), Err(OptionMatchError::Ambiguous));
        assert_eq!(name(c"status-l"), Err(OptionMatchError::Ambiguous));
        assert_eq!(name(c"[0]"), Err(OptionMatchError::Ambiguous));
        assert_eq!(name(c"nope"), Err(OptionMatchError::Unknown));
        assert_eq!(name(c"status[]"), Err(OptionMatchError::Unknown));
        assert_eq!(name(c"@mine[x]"), Ok((b"@mine".to_vec(), Some(BString::from(&b"x"[..])))));
    }
}
