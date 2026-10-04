use std::collections::BTreeMap;

use bstr::BString;

use crate::error::{FormatError, Result};
use crate::platform::bytes::c_string_bytes;

const PARSE_DEPTH_MAX: usize = 200;

/// One value in the restricted JSON format used by tmux layouts.
#[derive(Debug, PartialEq, Eq)]
pub struct Node {
    value: NodeValue,
}

#[derive(Debug, PartialEq, Eq)]
enum NodeValue {
    String(BString),
    Number(i64),
    Boolean(bool),
    Object(BTreeMap<BString, Node>),
    Array(Vec<Node>),
}

impl Node {
    /// Serializes this node as raw JSON bytes with bytewise sorted object keys.
    pub fn to_bytes(&self) -> BString {
        let mut output = Vec::new();
        self.append_to(&mut output);
        BString::from(output)
    }

    /// Finds a field when this node is an object.
    pub fn find(&self, key: &[u8]) -> Option<&Node> {
        let NodeValue::Object(fields) = &self.value else {
            return None;
        };
        fields.get(&BString::from(key))
    }

    /// Returns this node's string bytes.
    pub fn string(&self) -> Option<&[u8]> {
        let NodeValue::String(value) = &self.value else {
            return None;
        };
        Some(value)
    }

    /// Returns this node's signed integer.
    pub fn number(&self) -> Option<i64> {
        let NodeValue::Number(value) = &self.value else {
            return None;
        };
        Some(*value)
    }

    /// Returns this node's boolean.
    pub fn boolean(&self) -> Option<bool> {
        let NodeValue::Boolean(value) = &self.value else {
            return None;
        };
        Some(*value)
    }

    /// Returns this node when it is an object.
    pub fn object(&self) -> Option<&Node> {
        if !matches!(self.value, NodeValue::Object(_)) {
            return None;
        }
        Some(self)
    }

    /// Returns this node's array members in source order.
    pub fn array(&self) -> Option<&[Node]> {
        let NodeValue::Array(members) = &self.value else {
            return None;
        };
        Some(members)
    }

    /// Finds a required string field with the legacy diagnostic text.
    pub(crate) fn find_string(&self, key: &[u8]) -> Result<&[u8]> {
        let node = self.required(key)?;
        let Some(value) = node.string() else {
            return Err(FormatError::JsonFieldString {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    /// Finds a required integer field with the legacy diagnostic text.
    pub(crate) fn find_number(&self, key: &[u8]) -> Result<i64> {
        let node = self.required(key)?;
        let Some(value) = node.number() else {
            return Err(FormatError::JsonFieldNumber {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    /// Finds a required boolean field with the legacy diagnostic text.
    pub(crate) fn find_boolean(&self, key: &[u8]) -> Result<bool> {
        let node = self.required(key)?;
        let Some(value) = node.boolean() else {
            return Err(FormatError::JsonFieldBoolean {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    /// Finds a required object field with the legacy diagnostic text.
    pub(crate) fn find_object(&self, key: &[u8]) -> Result<&Node> {
        let node = self.required(key)?;
        let Some(value) = node.object() else {
            return Err(FormatError::JsonFieldObject {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    /// Finds a required array field with the legacy diagnostic text.
    pub(crate) fn find_array(&self, key: &[u8]) -> Result<&[Node]> {
        let node = self.required(key)?;
        let Some(value) = node.array() else {
            return Err(FormatError::JsonFieldArray {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    fn required(&self, key: &[u8]) -> Result<&Node> {
        let Some(node) = self.find(key) else {
            return Err(FormatError::JsonFieldMissing {
                key: BString::from(key),
            }
            .into());
        };
        Ok(node)
    }

    fn append_to(&self, output: &mut Vec<u8>) {
        match &self.value {
            NodeValue::String(value) => {
                output.push(b'"');
                output.extend_from_slice(value);
                output.push(b'"');
            }
            NodeValue::Number(value) => output.extend_from_slice(
                value
                    .to_string()
                    .as_bytes(),
            ),
            NodeValue::Boolean(true) => output.extend_from_slice(b"true"),
            NodeValue::Boolean(false) => output.extend_from_slice(b"false"),
            NodeValue::Object(fields) => {
                output.push(b'{');
                for (index, (key, value)) in fields
                    .iter()
                    .enumerate()
                {
                    if index != 0 {
                        output.push(b',');
                    }
                    output.push(b'"');
                    output.extend_from_slice(key);
                    output.extend_from_slice(b"\":");
                    value.append_to(output);
                }
                output.push(b'}');
            }
            NodeValue::Array(members) => {
                output.push(b'[');
                for (index, member) in members
                    .iter()
                    .enumerate()
                {
                    if index != 0 {
                        output.push(b',');
                    }
                    member.append_to(output);
                }
                output.push(b']');
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Comma,
    Colon,
    Quote,
    Value,
    Eof,
}

#[derive(Clone, Copy)]
struct Token {
    kind: TokenKind,
    offset: usize,
    length: usize,
}

struct Parser<'a> {
    input: &'a [u8],
    tokens: Vec<Token>,
    position: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a [u8], tokens: Vec<Token>) -> Self {
        Self {
            input,
            tokens,
            position: 0,
            depth: 0,
        }
    }

    fn parse(mut self) -> Result<Node> {
        if self
            .current()
            .kind
            != TokenKind::OpenObject
        {
            return Err(FormatError::JsonObjectExpected {
                token: self.current_input(),
            }
            .into());
        }
        let node = self.parse_object()?;
        if self
            .current()
            .kind
            != TokenKind::Eof
        {
            return Err(FormatError::JsonTrailingData {
                token: self.current_input(),
            }
            .into());
        }
        Ok(node)
    }

    fn parse_object(&mut self) -> Result<Node> {
        self.depth += 1;
        if self.depth > PARSE_DEPTH_MAX {
            return Err(FormatError::JsonDepthExceeded {
                token: self.current_input(),
            }
            .into());
        }
        self.advance();

        let mut fields = BTreeMap::new();
        while self
            .current()
            .kind
            != TokenKind::CloseObject
        {
            let key = self.parse_key()?;
            if fields.contains_key(&key) {
                return Err(FormatError::JsonKeyDuplicate {
                    token: self.current_input(),
                }
                .into());
            }
            if self
                .current()
                .kind
                != TokenKind::Colon
            {
                return Err(FormatError::JsonColonMissing {
                    token: self.current_input(),
                }
                .into());
            }
            self.advance();

            let node = match self
                .current()
                .kind
            {
                TokenKind::Quote => self.parse_string()?,
                TokenKind::Value => self.parse_scalar()?,
                TokenKind::OpenObject => self.parse_object()?,
                TokenKind::OpenArray => self.parse_array()?,
                _ => {
                    return Err(FormatError::JsonObjectValueInvalid {
                        token: self.current_input(),
                    }
                    .into());
                }
            };
            fields.insert(key, node);

            if self
                .current()
                .kind
                == TokenKind::Comma
            {
                if self
                    .next()
                    .kind
                    == TokenKind::CloseObject
                {
                    return Err(FormatError::JsonObjectInvalid {
                        token: self.current_input(),
                    }
                    .into());
                }
                self.advance();
            } else if self
                .current()
                .kind
                != TokenKind::CloseObject
            {
                return Err(FormatError::JsonObjectInvalid {
                    token: self.current_input(),
                }
                .into());
            }
        }
        self.advance();
        self.depth -= 1;
        Ok(Node {
            value: NodeValue::Object(fields),
        })
    }

    fn parse_array(&mut self) -> Result<Node> {
        self.advance();
        let mut members = Vec::new();
        while self
            .current()
            .kind
            != TokenKind::CloseArray
        {
            if self
                .current()
                .kind
                != TokenKind::OpenObject
            {
                return Err(FormatError::JsonArrayMemberInvalid {
                    token: self.current_input(),
                }
                .into());
            }
            members.push(self.parse_object()?);

            if self
                .current()
                .kind
                == TokenKind::Comma
            {
                if self
                    .next()
                    .kind
                    == TokenKind::CloseArray
                {
                    return Err(FormatError::JsonArrayInvalid {
                        token: self.current_input(),
                    }
                    .into());
                }
                self.advance();
            } else if self
                .current()
                .kind
                != TokenKind::CloseArray
            {
                return Err(FormatError::JsonArrayInvalid {
                    token: self.current_input(),
                }
                .into());
            }
        }
        self.advance();
        Ok(Node {
            value: NodeValue::Array(members),
        })
    }

    fn parse_key(&mut self) -> Result<BString> {
        let start = self
            .current()
            .offset;
        if self
            .current()
            .kind
            != TokenKind::Quote
        {
            return Err(FormatError::JsonKeyInvalid {
                token: BString::from(&self.input[start..]),
            }
            .into());
        }
        self.advance();

        let token = self.current();
        if token.kind != TokenKind::Value {
            return Err(FormatError::JsonKeyInvalid {
                token: BString::from(&self.input[start..]),
            }
            .into());
        }
        self.advance();
        if self
            .current()
            .kind
            != TokenKind::Quote
        {
            return Err(FormatError::JsonKeyInvalid {
                token: BString::from(&self.input[start..]),
            }
            .into());
        }
        self.advance();
        Ok(BString::from(&self.input[token.offset..token.offset + token.length]))
    }

    fn parse_string(&mut self) -> Result<Node> {
        let start = self
            .current()
            .offset;
        self.advance();
        let token = self.current();
        if token.kind != TokenKind::Value {
            return Err(FormatError::JsonStringInvalid {
                token: BString::from(&self.input[start..]),
            }
            .into());
        }
        self.advance();
        if self
            .current()
            .kind
            != TokenKind::Quote
        {
            return Err(FormatError::JsonStringInvalid {
                token: BString::from(&self.input[start..]),
            }
            .into());
        }
        self.advance();
        Ok(Node {
            value: NodeValue::String(BString::from(&self.input[token.offset..token.offset + token.length])),
        })
    }

    fn parse_scalar(&mut self) -> Result<Node> {
        let token = self.current();
        let value = &self.input[token.offset..token.offset + token.length];
        let is_number = value
            .first()
            .is_some_and(u8::is_ascii_digit)
            || value.first() == Some(&b'-')
                && value
                    .get(1)
                    .is_some_and(u8::is_ascii_digit);
        if is_number {
            return self.parse_number(token, value);
        }
        self.parse_boolean(token, value)
    }

    fn parse_number(&mut self, token: Token, value: &[u8]) -> Result<Node> {
        let leading_zero = value.first() == Some(&b'0') && value.len() != 1;
        let negative_leading_zero = value.starts_with(b"-0") && value.len() != 2;
        if leading_zero || negative_leading_zero {
            return Err(FormatError::JsonNumberInvalid {
                token: BString::from(&self.input[token.offset..]),
            }
            .into());
        }
        let Ok(text) = std::str::from_utf8(value) else {
            return Err(FormatError::JsonNumberInvalid {
                token: BString::from(&self.input[token.offset..]),
            }
            .into());
        };
        let Ok(number) = text.parse::<i64>() else {
            return Err(FormatError::JsonNumberInvalid {
                token: BString::from(&self.input[token.offset..]),
            }
            .into());
        };
        self.advance();
        Ok(Node {
            value: NodeValue::Number(number),
        })
    }

    fn parse_boolean(&mut self, token: Token, value: &[u8]) -> Result<Node> {
        let boolean = match value {
            b"true" => true,
            b"false" => false,
            _ => {
                return Err(FormatError::JsonBooleanInvalid {
                    token: BString::from(&self.input[token.offset..]),
                }
                .into());
            }
        };
        self.advance();
        Ok(Node {
            value: NodeValue::Boolean(boolean),
        })
    }

    fn current(&self) -> Token {
        self.tokens[self.position]
    }

    fn next(&self) -> Token {
        self.tokens[self.position + 1]
    }

    fn advance(&mut self) {
        self.position += 1;
    }

    fn current_input(&self) -> BString {
        BString::from(
            &self.input[self
                .current()
                .offset..],
        )
    }
}

/// Parses the restricted JSON accepted by tmux layout strings.
pub(crate) fn parse(input: &[u8]) -> Result<Node> {
    let input = c_string_bytes(input);
    if input.is_empty() {
        return Err(FormatError::JsonInputEmpty.into());
    }
    let tokens = tokenize(input)?;
    Parser::new(input, tokens).parse()
}

fn tokenize(input: &[u8]) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut in_string = false;
    let mut index = 0;
    let mut last_location = 0;

    while index < input.len() {
        last_location = index;
        let byte = input[index];
        let kind = if in_string && byte != b'"' {
            TokenKind::Value
        } else {
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' => {
                    index += 1;
                    continue;
                }
                b'{' => TokenKind::OpenObject,
                b'}' => TokenKind::CloseObject,
                b'[' => TokenKind::OpenArray,
                b']' => TokenKind::CloseArray,
                b',' => TokenKind::Comma,
                b':' => TokenKind::Colon,
                b'"' => TokenKind::Quote,
                _ => TokenKind::Value,
            }
        };
        let length = if kind == TokenKind::Value {
            let Some(length) = tokenize_value(&tokens, input, index) else {
                return Err(FormatError::JsonTokenInvalid {
                    token: BString::from(&input[index..]),
                }
                .into());
            };
            length
        } else {
            1
        };
        tokens.push(Token {
            kind,
            offset: index,
            length,
        });
        if kind == TokenKind::Quote {
            in_string = !in_string;
        }
        index += length;
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        offset: last_location,
        length: 0,
    });
    Ok(tokens)
}

fn tokenize_value(tokens: &[Token], input: &[u8], start: usize) -> Option<usize> {
    let previous = tokens.last()?;
    if previous.kind == TokenKind::Quote {
        return tokenize_string(input, start);
    }
    if previous.kind != TokenKind::Colon {
        return None;
    }

    let mut length = 0;
    loop {
        if start + length == input.len() {
            return None;
        }
        length += 1;
        let byte = input.get(start + length)?;
        if matches!(byte, b']' | b'}' | b',') || byte.is_ascii_whitespace() {
            return Some(length);
        }
    }
}

fn tokenize_string(input: &[u8], start: usize) -> Option<usize> {
    let mut length = 0;
    loop {
        let byte = *input.get(start + length)?;
        if byte == b'"' {
            return Some(length);
        }
        if byte < 0x20 {
            return None;
        }
        if byte != b'\\' {
            length += 1;
            continue;
        }

        length += 1;
        match input.get(start + length)? {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => length += 1,
            b'u' => {
                let digits = input.get(start + length + 1..start + length + 5)?;
                if !digits
                    .iter()
                    .all(u8::is_ascii_hexdigit)
                {
                    return None;
                }
                length += 5;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;

    mod diagnostics {
        use super::*;

        /// Given raw field names, when a required field has the wrong type, then its bytes survive.
        #[test]
        fn raw_field_names_survive() {
            // Given
            let root = parse(b"{\"raw-\xff\":true}").unwrap();

            // When / Then
            assert_eq!(
                root.find_string(b"raw-\xff")
                    .unwrap_err()
                    .message(),
                b"key \"raw-\xff\" expected a string"
            );
            assert_eq!(
                root.find_number(b"raw-\xff")
                    .unwrap_err()
                    .message(),
                b"key \"raw-\xff\" expected a number"
            );
            assert_eq!(
                root.find_object(b"raw-\xff")
                    .unwrap_err()
                    .message(),
                b"key \"raw-\xff\" expected an object"
            );
            assert_eq!(
                root.find_array(b"raw-\xff")
                    .unwrap_err()
                    .message(),
                b"key \"raw-\xff\" expected an array"
            );
            assert_eq!(
                root.find_boolean(b"missing-\xfe")
                    .unwrap_err()
                    .message(),
                b"key \"missing-\xfe\" not found"
            );
        }

        /// Given excess trailing bytes, when parsing fails, then the context is eight raw bytes plus ellipsis.
        #[test]
        fn context_keeps_raw_bytes() {
            // Given / When / Then
            assert_eq!(
                parse(b"{}{\"\xff\":123456789}")
                    .unwrap_err()
                    .message(),
                b"unexpected trailing data: {\"\xff\":123..."
            );
        }
    }

    mod serialization {
        use super::*;

        /// Given a raw-byte key and nested values, when serialized, then sorting and scalar spelling survive.
        #[test]
        fn nested_values_keep_bytewise_keys_and_boolean_spelling() {
            // Given
            let node = parse(b"{\"\xff\":false,\"a\":{\"list\":[{}, {\"n\":-1}],\"flag\":true}}").unwrap();

            // When
            let output = node.to_bytes();

            // Then
            assert_eq!(output.as_slice(), b"{\"a\":{\"flag\":true,\"list\":[{},{\"n\":-1}]},\"\xff\":false}");
        }
    }

    mod truncated_values {
        use super::*;

        /// Given a number without its delimiter, when parsed, then tokenization rejects the truncated value.
        #[test]
        fn missing_delimiters_keep_the_tokenization_error() {
            // Given
            let cases: [&[u8]; 3] = [b"{\"a\":1", b"{\"a\":true", b"{\"a\":-12"];

            // When / Then
            for input in cases {
                let error = parse(input).unwrap_err();
                assert!(
                    error
                        .message()
                        .starts_with(b"tokenization error: "),
                    "{input:?}: {error:?}"
                );
            }
        }
    }

    fn emit(input: &[u8]) -> BString {
        let node = parse(input).expect("test input parses");
        node.to_bytes()
    }

    #[test]
    fn reports_legacy_parse_errors() {
        for (input, expected) in [
            (b"".as_slice(), b"empty input".as_slice()),
            (b"[]", b"expected object: []"),
            (b"{\"a\":}", b"unexpected value when parsing object: }"),
            (b"{\"a\":01}", b"invalid number: 01}"),
            (b"{\"a\":truth}", b"invalid boolean: truth}"),
            (b"{\"a\":\"\\x\"}", b"tokenization error: \\x\"}"),
            (b"{\"a\":1,}", b"invalid object: ,}"),
            (b"{\"a\":[] ,\"a\":[]}", b"duplicate key: :[]}"),
        ] {
            assert_eq!(
                parse(input)
                    .unwrap_err()
                    .message(),
                expected
            );
        }
    }

    #[test]
    fn enforces_the_restricted_nesting_and_array_grammar() {
        // A bare value may only follow a colon or quote, so C fails this in the tokenizer.
        assert_eq!(
            parse(b"{\"items\":[1]}")
                .unwrap_err()
                .message(),
            b"tokenization error: 1]}"
        );
        assert_eq!(
            parse(b"{\"items\":[\"a\"]}")
                .unwrap_err()
                .message(),
            b"invalid array member: \"a\"]}"
        );

        let mut input = Vec::new();
        for _ in 0..200 {
            input.extend_from_slice(b"{\"a\":");
        }
        input.extend_from_slice(b"{}");
        input.resize(input.len() + 200, b'}');
        let error = parse(&input).unwrap_err();
        assert!(
            error
                .message()
                .starts_with(b"parse depth exceeded: ")
        );
    }

    #[test]
    fn preserves_escapes_and_non_utf8_bytes() {
        assert_eq!(
            emit(b"{\"text\":\"quote\\\" slash\\\\ newline\\n\",\"raw\":\"\xff\"}"),
            b"{\"raw\":\"\xff\",\"text\":\"quote\\\" slash\\\\ newline\\n\"}"
        );
    }

    #[test]
    fn parses_i64_limits_and_rejects_overflow() {
        assert_eq!(
            emit(b"{\"min\":-9223372036854775808,\"max\":9223372036854775807}"),
            b"{\"max\":9223372036854775807,\"min\":-9223372036854775808}"
        );
        assert_eq!(
            parse(b"{\"value\":9223372036854775808}")
                .unwrap_err()
                .message(),
            b"invalid number: 92233720..."
        );
    }

    #[test]
    fn queries_values_without_exposing_the_representation() {
        let root = parse(b"{\"flag\":true,\"items\":[{\"i\":1},{\"i\":2}],\"name\":\"n\"}").unwrap();
        assert_eq!(
            root.find_string(b"name")
                .unwrap(),
            b"n"
        );
        assert!(
            root.find_boolean(b"flag")
                .unwrap()
        );
        let items = root
            .find_array(b"items")
            .unwrap();
        assert_eq!(
            items[0]
                .find_number(b"i")
                .unwrap(),
            1
        );
        assert_eq!(
            items[1]
                .find_number(b"i")
                .unwrap(),
            2
        );
        assert_eq!(
            root.find_number(b"name")
                .unwrap_err()
                .message(),
            b"key \"name\" expected a number"
        );
        assert_eq!(
            root.find_string(b"missing")
                .unwrap_err()
                .message(),
            b"key \"missing\" not found"
        );
    }

    #[test]
    fn serializes_sorted_objects_and_source_ordered_arrays() {
        assert_eq!(
            emit(b"{\"z\":0,\"items\":[{\"z\":1,\"a\":2},{\"b\":3},{\"a\":4}],\"a\":9}"),
            b"{\"a\":9,\"items\":[{\"a\":2,\"z\":1},{\"b\":3},{\"a\":4}],\"z\":0}"
        );
    }

    #[test]
    fn input_stops_at_the_first_nul_like_the_old_c_api() {
        assert_eq!(emit(b"{\"a\":1}\0ignored"), b"{\"a\":1}");
    }
}
