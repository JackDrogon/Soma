use crate::kernel::error::{FormatError, Result};
use bstr::BString;
use std::collections::BTreeMap;

/// One value in the restricted JSON format used by tmux layouts.
/// Owns its descendants and raw string bytes; parsed strings retain validated escape spellings.
/// Mirrors tmux's `struct json_node` without parent pointers; object maps own their field names.
#[derive(Debug, PartialEq, Eq)]
pub struct Node {
    value: NodeValue,
}

/// Owned alternatives of a restricted layout JSON value; objects have bytewise-sorted unique keys.
/// Parsing accepts integer and boolean scalars, and arrays of objects, but not null or floats.
/// Replaces `enum json_node_type` and the value union in tmux's `struct json_node`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NodeValue {
    String(BString),
    Number(i64),
    Boolean(bool),
    Object(BTreeMap<BString, Node>),
    Array(Vec<Node>),
}

impl Node {
    /// Takes ownership of a value validated by the layout JSON parser.
    pub(super) fn new(value: NodeValue) -> Self {
        Self {
            value,
        }
    }

    /// Serializes this node as raw JSON bytes with bytewise sorted object keys.
    /// Port of `json_to_string()`; validated stored escapes are emitted without re-encoding.
    pub fn to_bytes(&self) -> BString {
        let mut output = Vec::new();
        self.append_to(&mut output);
        BString::from(output)
    }

    /// Finds a borrowed field, returning `None` for a missing key or a non-object node.
    /// Port of `json_find()`.
    pub fn find(&self, key: &[u8]) -> Option<&Node> {
        let NodeValue::Object(fields) = &self.value else {
            return None;
        };
        fields.get(&BString::from(key))
    }

    /// Borrows raw string bytes, returning `None` when the node has another value kind.
    /// Port of `json_get_string()`.
    pub fn string(&self) -> Option<&[u8]> {
        let NodeValue::String(value) = &self.value else {
            return None;
        };
        Some(value)
    }

    /// Copies the signed integer, returning `None` when the node has another value kind.
    /// Port of `json_get_number()`.
    pub fn number(&self) -> Option<i64> {
        let NodeValue::Number(value) = &self.value else {
            return None;
        };
        Some(*value)
    }

    /// Copies the boolean, returning `None` when the node has another value kind.
    /// Port of `json_get_boolean()`.
    pub fn boolean(&self) -> Option<bool> {
        let NodeValue::Boolean(value) = &self.value else {
            return None;
        };
        Some(*value)
    }

    /// Borrows this node as an object, returning `None` for any other value kind.
    /// Port of `json_get_object()`.
    pub fn object(&self) -> Option<&Node> {
        if !matches!(self.value, NodeValue::Object(_)) {
            return None;
        }
        Some(self)
    }

    /// Borrows array members in source order, returning `None` for a non-array node.
    /// Port of `json_get_array()` with borrowed slice iteration instead of an intrusive queue.
    pub fn array(&self) -> Option<&[Node]> {
        let NodeValue::Array(members) = &self.value else {
            return None;
        };
        Some(members)
    }

    /// Finds a required string field with the legacy diagnostic text.
    /// Reports a missing-field error before a wrong-value-kind error; does not decode escapes.
    /// Port of `json_find_string()`.
    pub fn find_string(&self, key: &[u8]) -> Result<&[u8]> {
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
    /// Reports a missing-field error before a wrong-value-kind error.
    /// Port of `json_find_number()`.
    pub fn find_number(&self, key: &[u8]) -> Result<i64> {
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
    /// Reports a missing-field error before a wrong-value-kind error.
    /// Port of `json_find_boolean()`.
    pub fn find_boolean(&self, key: &[u8]) -> Result<bool> {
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
    /// Reports a missing-field error before a wrong-value-kind error.
    /// Port of `json_find_object()`.
    pub fn find_object(&self, key: &[u8]) -> Result<&Node> {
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
    /// Reports a missing-field error before a wrong-value-kind error.
    /// Port of `json_find_array()`.
    pub fn find_array(&self, key: &[u8]) -> Result<&[Node]> {
        let node = self.required(key)?;
        let Some(value) = node.array() else {
            return Err(FormatError::JsonFieldArray {
                key: BString::from(key),
            }
            .into());
        };
        Ok(value)
    }

    /// Requires an object field, reporting `JsonFieldMissing` for absent keys or non-object receivers.
    fn required(&self, key: &[u8]) -> Result<&Node> {
        let Some(node) = self.find(key) else {
            return Err(FormatError::JsonFieldMissing {
                key: BString::from(key),
            }
            .into());
        };
        Ok(node)
    }

    /// Appends compact JSON recursively, preserving stored escape bytes and ordered object keys.
    /// Values come from the restricted parser, so strings already carry validated JSON escapes.
    /// Port of `json_string_append()`.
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

#[cfg(test)]
mod tests {
    use crate::kernel::error::Message;
    use crate::platform::json::parse;
    use bstr::BString;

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

    fn emit(input: &[u8]) -> BString {
        let node = parse(input).expect("test input parses");
        node.to_bytes()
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
}
