use std::collections::BTreeMap;
use std::str;

use bstr::BString;
use soma_error::error::{FormatError, Result};
use soma_text::c_string::c_string_bytes;

use crate::node::{Node, NodeValue};

const PARSE_DEPTH_MAX: usize = 200;

/// Consumes owned tokens over borrowed input and builds an owned layout JSON tree.
/// Tokenization supplies an EOF sentinel; object recursion is limited by `PARSE_DEPTH_MAX`.
/// Combines `struct json_parse_ctx` with ownership of the upstream token array and a cursor.
struct Parser<'a> {
    input: &'a [u8],
    tokens: Vec<Token>,
    position: usize,
    depth: usize,
}

/// Restricted JSON token category, including an explicit end sentinel for parser lookahead.
/// Mirrors tmux's `enum json_token_type`.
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

/// Byte range into the parser's borrowed input; quote delimiters are separate from string contents.
/// Mirrors tmux's `struct json_token`; offsets and lengths are measured in bytes.
#[derive(Clone, Copy)]
struct Token {
    kind: TokenKind,
    offset: usize,
    length: usize,
}

impl<'a> Parser<'a> {
    /// Takes a tokenized input with its EOF sentinel and starts before the root object.
    fn new(input: &'a [u8], tokens: Vec<Token>) -> Self {
        Self {
            input,
            tokens,
            position: 0,
            depth: 0,
        }
    }

    /// Consumes one root object, rejecting a non-object root or trailing tokens with format errors.
    /// Port of `json_parse_tokens()`.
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

    /// Consumes the current opening brace and builds unique-key fields until its closing brace.
    /// Reports depth, key, colon, value or separator errors in encounter order; advances past the close.
    /// Port of `json_parse_object()`.
    ///
    /// # Errors
    /// Returns the first depth, duplicate-key, field-syntax, value or separator refusal without rewinding.
    fn parse_object(&mut self) -> Result<Node> {
        // Step 1: charge object depth before advancing, so a depth refusal still points at its opening brace.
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
            // Step 2: validate key uniqueness before the colon and value, retaining tmux's diagnostic priority.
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

            // Step 3: finish the owned value before insertion, so a failed child never enters the object.
            let node = self.parse_object_value()?;
            fields.insert(key, node);

            // Step 4: consume only valid separators; trailing commas keep their original error cursor.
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
        Ok(Node::new(NodeValue::Object(fields)))
    }

    /// Consumes the value following a validated object key and colon, preserving the raw token context.
    /// Port of the value dispatch in `json_parse_object()`; arrays intentionally accept only objects.
    ///
    /// # Errors
    /// Returns the selected child parser's refusal, or `JsonObjectValueInvalid` for a non-value token.
    fn parse_object_value(&mut self) -> Result<Node> {
        match self
            .current()
            .kind
        {
            TokenKind::Quote => self.parse_string(),
            TokenKind::Value => self.parse_scalar(),
            TokenKind::OpenObject => self.parse_object(),
            TokenKind::OpenArray => self.parse_array(),
            _ => Err(FormatError::JsonObjectValueInvalid {
                token: self.current_input(),
            }
            .into()),
        }
    }

    /// Consumes an array containing only objects, preserving member order and advancing past its close.
    /// Reports non-object members and invalid separators, including a trailing comma.
    /// Port of `json_parse_array()`.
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
        Ok(Node::new(NodeValue::Array(members)))
    }

    /// Copies a quoted key's validated raw bytes and advances past its closing quote.
    /// Reports `JsonKeyInvalid` when the quote/value/quote token sequence is incomplete.
    /// Port of `json_parse_key()`; empty keys lack a value token and are rejected.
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

    /// Consumes a quoted value without decoding escapes, reporting an incomplete string token sequence.
    /// Port of `json_parse_string()`; empty strings lack a value token and are rejected.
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
        Ok(Node::new(NodeValue::String(BString::from(&self.input[token.offset..token.offset + token.length]))))
    }

    /// Dispatches the current value token to integer or boolean parsing from its initial bytes.
    /// Only a successful scalar parser advances the cursor; invalid spellings retain typed errors.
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

    /// Consumes a signed `i64` token, rejecting leading zeroes, invalid bytes and overflow.
    /// Failure reports `JsonNumberInvalid` with context from the token's original offset.
    /// Port of `json_parse_number()`.
    fn parse_number(&mut self, token: Token, value: &[u8]) -> Result<Node> {
        let leading_zero = value.first() == Some(&b'0') && value.len() != 1;
        let negative_leading_zero = value.starts_with(b"-0") && value.len() != 2;
        if leading_zero || negative_leading_zero {
            return Err(FormatError::JsonNumberInvalid {
                token: BString::from(&self.input[token.offset..]),
            }
            .into());
        }
        let Ok(text) = str::from_utf8(value) else {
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
        Ok(Node::new(NodeValue::Number(number)))
    }

    /// Consumes exactly `true` or `false`; other spellings produce `JsonBooleanInvalid` without advancing.
    /// Port of `json_parse_boolean()`.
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
        Ok(Node::new(NodeValue::Boolean(boolean)))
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

    /// Copies diagnostic context from the current token to the end of the borrowed input.
    fn current_input(&self) -> BString {
        BString::from(
            &self.input[self
                .current()
                .offset..],
        )
    }
}

/// Parses the restricted JSON accepted by tmux layout strings.
/// Reads bytes before the first NUL and returns an owned object tree, or a typed format error for
/// empty input, invalid tokens, unsupported values, excess object depth or trailing data.
/// Port of `json_parse()`; quoted keys and string values must be nonempty.
pub fn parse(input: &[u8]) -> Result<Node> {
    let input = c_string_bytes(input);
    if input.is_empty() {
        return Err(FormatError::JsonInputEmpty.into());
    }
    let tokens = tokenize(input)?;
    Parser::new(input, tokens).parse()
}

/// Builds byte-range tokens and an EOF sentinel, ignoring whitespace outside quoted strings.
/// Validates string escapes and scalar token boundaries; malformed values produce `JsonTokenInvalid`.
/// Port of `json_tokenize_input()`.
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

/// Measures a value after a quote or colon, using the preceding token to select string scanning.
/// Returns `None` for invalid placement or a scalar without a terminating delimiter or whitespace.
/// Port of `json_tokenize_value()`'s placement and scalar scan.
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

/// Measures string contents up to an unescaped quote, validating escapes without decoding them.
/// Returns `None` for control bytes, bad escapes, incomplete Unicode escapes or truncated input.
/// Extracted from `json_tokenize_value()`'s quoted-string scan.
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
    use soma_error::error::Message;

    use super::{BString, parse};

    mod diagnostics {
        use super::{Message, parse};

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

    mod truncated_values {
        use super::{Message, parse};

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
    fn input_stops_at_the_first_nul_like_the_old_c_api() {
        assert_eq!(emit(b"{\"a\":1}\0ignored"), b"{\"a\":1}");
    }
}
