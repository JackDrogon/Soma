use super::*;

/// One parsed modifier and its already-expanded byte arguments.
pub(super) struct FormatModifier {
    name: BString,
    args: Vec<BString>,
}

impl FormatModifier {
    /// The modifier's byte name, without interpreting its contents as UTF-8.
    pub(super) fn name(&self) -> &[u8] {
        &self.name
    }

    /// Arguments in the order the parser expanded them.
    pub(super) fn arguments(&self) -> &[BString] {
        &self.args
    }

    /// Returns an argument whose presence was established by the modifier's rule.
    pub(super) fn argument(&self, index: usize) -> &[u8] {
        &self.args[index]
    }

    /// Applies substitution flags and preserves the input when the regex is invalid.
    pub(super) fn substitute(&self, text: &[u8], pattern: &[u8], replacement: &[u8]) -> BString {
        let case_insensitive = self
            .args
            .get(2)
            .is_some_and(|flags| flags.contains(&b'i'));
        match regsub(pattern, replacement, text, case_insensitive) {
            Some(value) => value,
            None => BString::from(text),
        }
    }

    /// Applies this modifier's glob, regex or fuzzy rule to raw bytes.
    pub(super) fn match_value(&self, core: &CoreState, pattern: &[u8], text: &[u8]) -> BString {
        let flags = self
            .args
            .first()
            .map_or(b"".as_slice(), |flags| flags.as_slice());
        if flags.contains(&b'p') {
            return format_match_fuzzy(core, pattern, text, true);
        }
        if flags.contains(&b'z') {
            return format_match_fuzzy(core, pattern, text, false);
        }
        if !flags.contains(&b'r') {
            return bool_value(fnmatch::matches(pattern, text, flags.contains(&b'i')));
        }
        bool_value(regsub::regex_matches(pattern, text, flags.contains(&b'i')))
    }
}

pub(super) fn quote_shell(value: &[u8]) -> BString {
    const SPECIAL: &[u8] = b"|&;<>(){}$`\\\"'*?[# =%\n\t";

    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if SPECIAL.contains(&byte) {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted.into()
}

pub(super) fn quote_shell_single(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 4 + 2);
    quoted.push(b'\'');
    for &byte in value {
        if byte == b'\'' {
            quoted.extend_from_slice(br"'\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted.into()
}

pub(super) fn quote_style(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if byte == b'#' {
            quoted.push(b'#');
        }
        quoted.push(byte);
    }
    quoted.into()
}

fn format_add_modifier(list: &mut Vec<FormatModifier>, name: &[u8], args: Vec<BString>) {
    list.push(FormatModifier {
        name: BString::from(name),
        args,
    });
}

/// Parses modifier arguments in their original expansion order.
pub(super) struct ModifierParser<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> ModifierParser<'e, 'tree, 'core> {
    /// Borrows the engine so argument expansion retains its limits and effect order.
    pub(super) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Parses the modifier prefix and returns the byte offset of its value expression.
    pub(super) fn parse(&mut self, input: &[u8]) -> (Vec<FormatModifier>, usize) {
        let mut offset = 0;
        let mut list = Vec::new();
        while offset < input.len() && input[offset] != b':' {
            if input[offset] == b';' {
                offset += 1;
            }
            if offset == input.len() {
                break;
            }
            let next_is_end = input
                .get(offset + 1)
                .is_some_and(|byte| matches!(byte, b';' | b':'));
            if b"labdnwETSWPOVL!<>A".contains(&input[offset]) && next_is_end {
                format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
                offset += 1;
            } else if input
                .get(offset..offset + 2)
                .is_some_and(|name| matches!(name, b"||" | b"&&" | b"!!" | b"!=" | b"==" | b"<=" | b">="))
                && input
                    .get(offset + 2)
                    .is_some_and(|byte| matches!(byte, b';' | b':'))
            {
                format_add_modifier(&mut list, &input[offset..offset + 2], Vec::new());
                offset += 2;
            } else {
                if !b"ImCLNPSOVst=pReqWcA".contains(&input[offset]) {
                    break;
                }
                let name = input[offset];
                if next_is_end {
                    format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
                    offset += 1;
                } else {
                    let mut args = Vec::new();
                    // At the end of the text C read the terminating NUL: not punctuation, so the
                    // unwrapped-argument search below finds no end and gives up.
                    let delimiter = match input.get(offset + 1) {
                        Some(&byte) => byte,
                        None => 0,
                    };
                    if !delimiter.is_ascii_punctuation() || delimiter == b'-' {
                        let Some(end) = format_skip_bytes(Some(self.expander), input, offset + 1, b":;") else {
                            break;
                        };
                        let value = self
                            .expander
                            .unescape_bytes(&input[offset + 1..end]);
                        let expanded = self
                            .expander
                            .expand_bytes(&value);
                        args.push(expanded);
                        format_add_modifier(&mut list, &[name], args);
                        offset = end;
                    } else {
                        offset += 1;
                        loop {
                            if input[offset] == delimiter
                                && input
                                    .get(offset + 1)
                                    .is_some_and(|byte| matches!(byte, b';' | b':'))
                            {
                                offset += 1;
                                break;
                            }
                            let ends = [delimiter, b';', b':'];
                            let Some(end) = format_skip_bytes(Some(self.expander), input, offset + 1, &ends)
                            else {
                                break;
                            };
                            let value = self
                                .expander
                                .unescape_bytes(&input[offset + 1..end]);
                            let expanded = self
                                .expander
                                .expand_bytes(&value);
                            args.push(expanded);
                            offset = end;
                            if matches!(input[offset], b';' | b':') {
                                break;
                            }
                        }
                        format_add_modifier(&mut list, &[name], args);
                    }
                }
            }
        }
        if input.get(offset) != Some(&b':') {
            return (Vec::new(), 0);
        }
        (list, offset + 1)
    }
}

fn format_match_fuzzy(core: &CoreState, pattern: &[u8], text: &[u8], positions: bool) -> BString {
    let mut buffer = Vec::new();
    let width = format_width(core.utf8(), text).max(1);
    let matches =
        core.with_style_hyperlinks(|links| fuzzy_match(core.utf8(), links, pattern, text, width, None));
    let Some(matches) = matches else {
        return BString::from(if positions { b"".as_slice() } else { b"0".as_slice() });
    };
    if !positions {
        return BString::from(b"1");
    }
    for i in 0..width {
        if matches[(i >> 3) as usize] & 1 << (i & 0x7) != 0 {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
    }
    buffer.into()
}

pub(super) fn bool_value(value: bool) -> BString {
    BString::from(if value { b"1" } else { b"0" })
}

#[cfg(test)]
mod tests {
    use super::*;

    mod substitution {
        use super::*;

        /// Given substitutions with flags, invalid regex and raw bytes, when applied, then fallback stays exact.
        #[test]
        fn substitution_flags_and_errors_preserve_byte_results() {
            // Given
            let cases = [
                (b"".as_slice(), b"abc".as_slice(), b"X".as_slice(), b"ABCabc".as_slice(), b"ABCX".as_slice()),
                (b"i", b"abc", b"X", b"ABCabc", b"XX"),
                (b"", b"[", b"X", b"a\xff", b"a\xff"),
                (b"", b"z", b"X", b"a\xff", b"a\xff"),
                (b"", b"(a)", b"\\1\\1", b"a\xff", b"aa\xff"),
            ];

            // When / Then
            for (flags, pattern, replacement, input, expected) in cases {
                let modifier = FormatModifier {
                    name: BString::from(b"s"),
                    args: vec![BString::from(pattern), BString::from(replacement), BString::from(flags)],
                };
                let actual = modifier.substitute(input, pattern, replacement);
                assert_eq!(actual.as_slice(), expected, "pattern {pattern:?}, flags {flags:?}, input {input:?}");
            }
        }
    }

    mod regex_matching {
        /// Given regex flags and byte patterns, when matching, then invalid syntax is false and raw bytes survive.
        #[test]
        fn regex_flags_and_invalid_patterns_keep_their_result_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            for (input, expected) in [
                (b"#{m/r:^a.*z$,abz}".as_slice(), b"1".as_slice()),
                (b"#{m/ri:^abc$,ABC}", b"1"),
                (b"#{m/r:^abc$,ABC}", b"0"),
                (b"#{m/r:[,abc}", b"0"),
                (b"#{m/r:^\xff$,\xff}", b"1"),
            ] {
                // When
                let actual = tree.expand(input);
                // Then
                assert_eq!(actual.as_slice(), expected, "input {input:?}");
            }
        }
    }

    mod matching_modes {
        /// Given glob and fuzzy modifiers, when expanded, then flags select result bytes and positions.
        #[test]
        fn glob_and_fuzzy_flags_keep_their_result_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = crate::format::test_support::tree(&core);
            for (input, expected) in [
                (b"#{m:a*,abc}".as_slice(), b"1".as_slice()),
                (b"#{m:a*,ABC}", b"0"),
                (b"#{m/i:a*,ABC}", b"1"),
                (b"#{m:\xff*,\xffa}", b"1"),
                (b"#{m/z:ac,abc}", b"1"),
                (b"#{m/z:az,abc}", b"0"),
                (b"#{m/p:abc,abc}", b"0,1,2"),
                (b"#{m/p:az,abc}", b""),
            ] {
                // When
                let actual = tree.expand(input);
                // Then
                assert_eq!(actual.as_slice(), expected, "input {input:?}");
            }
        }
    }

    #[test]
    fn byte_quoting_preserves_non_utf8() {
        assert_eq!(quote_shell(b"a b\xff").as_slice(), b"a\\ b\xff");
        assert_eq!(quote_shell_single(b"it's\xff").as_slice(), b"'it'\\''s\xff'");
        assert_eq!(quote_style(b"a#\xff").as_slice(), b"a##\xff");
    }
}
