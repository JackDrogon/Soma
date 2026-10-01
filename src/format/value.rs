use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    mod account_names {
        use super::*;

        /// Given the real UID, when its name is read, then libc's raw database bytes are returned.
        #[test]
        fn user_name_matches_the_password_database() {
            // Given
            let uid = nix::unistd::getuid();
            let output = std::process::Command::new("/usr/bin/timeout")
                .args(["2", "/usr/bin/getent", "passwd"])
                .arg(
                    uid.as_raw()
                        .to_string(),
                )
                .output()
                .expect("password database oracle starts");
            assert!(
                output
                    .status
                    .success(),
                "{output:?}"
            );
            let expected = output
                .stdout
                .split(|byte| *byte == b':')
                .next()
                .unwrap();
            // When / Then
            assert_eq!(user_name(uid), Some(BString::from(expected)));
            assert_eq!(user_name(nix::unistd::Uid::from_raw(u32::MAX)), None);
        }
    }

    #[test]
    fn scratch_builders_preserve_raw_bytes_and_order() {
        let raw = [b'a', 0xff, b'b', 0];
        let mut buffer = vec![b'x', b','];
        buffer.extend_from_slice(c_string_bytes(&raw));
        buffer.push(b',');
        append_decimal(&mut buffer, 42);
        assert_eq!(buffer, [b'x', b',', b'a', 0xff, b'b', b',', b'4', b'2']);
    }

    #[test]
    fn format_byte_boundary_adds_one_terminator_and_preserves_empty_semantics() {
        let value = build_c_string_or_fatal(|value| value.bytes(&[b'a', 0xff, b'b']));
        assert_eq!(value.to_bytes_with_nul(), &[b'a', 0xff, b'b', 0]);
        let empty = build_c_string_or_fatal(|value| value.bytes(b""));
        assert_eq!(empty.to_bytes_with_nul(), &[0]);
        // The list callbacks report an empty join as no key at all.
        assert!(nonempty_value(&[]).is_none());
        assert_eq!(
            nonempty_value(&[b'a', 0xff])
                .as_ref()
                .map(|value| value.as_slice()),
            Some([b'a', 0xff].as_slice())
        );
    }

    #[test]
    fn a_bounded_field_stops_at_its_length_or_at_an_embedded_nul() {
        // A grid cell's length, not its remaining storage, bounds the value.
        let mut data = [0xffu8; 32];
        data[..3].copy_from_slice(&[0xe2, 0x82, 0xac]);
        assert_eq!(bounded_value(&data, 3).as_bytes(), &[0xe2, 0x82, 0xac]);
        let mut truncated = [0xffu8; 32];
        truncated[..3].copy_from_slice(b"a\0b");
        assert_eq!(bounded_value(&truncated, 3).as_bytes(), b"a");
        assert_eq!(bounded_value(&data, 0).as_bytes(), b"");
    }
}

pub(super) fn append_decimal(buffer: &mut Vec<u8>, value: u32) {
    buffer.extend_from_slice(
        value
            .to_string()
            .as_bytes(),
    );
}

/// One value a callback assembled itself, the old `format_printf`.
///
/// `xvasprintf` ended the process when it could not allocate. The byte builder
/// keeps that: a callback has no partial value worth returning.
pub(super) fn composed_value(build: impl FnOnce(&mut ByteWriter)) -> BString {
    let bytes = match try_build_bytes(build) {
        Ok(bytes) => bytes,
        Err(_) => crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"),
    };
    owned_format_value(bytes)
}

/// One value a callback already knows in full, such as a flag's `0` or `1`.
pub(super) fn literal_value(bytes: &[u8]) -> BString {
    composed_value(|message| message.bytes(bytes))
}

/// One plain number, the old `format_printf` with a single integer conversion.
///
/// The `Some` belongs here: a callback only reaches this once it has decided the
/// key has a value, and repeating the wrapper at every arithmetic call site
/// would bury that decision. The caller picks the Rust type, so the width
/// C spelled in the conversion is no longer a second place to keep in step.
pub(super) fn number_value(value: impl ::core::fmt::Display) -> Option<BString> {
    Some(composed_value(|message| write!(message, "{value}")))
}

/// One object id, the `%`, `$` or `@` prefix C put in front of the number.
pub(super) fn id_value(prefix: char, id: u32) -> Option<BString> {
    Some(composed_value(|message| write!(message, "{prefix}{id}")))
}

/// A timestamp spelled the way both readers of a time spell it: C's `%lld` of
/// the seconds, with the microseconds dropped.
pub(super) fn seconds_value(seconds: i64) -> BString {
    composed_value(|message| write!(message, "{seconds}"))
}

/// Copies borrowed bytes while preserving the old first-NUL value boundary.
pub(super) fn copied_value(value: &[u8]) -> BString {
    literal_value(c_string_bytes(value))
}

/// One value read out of a bounded byte field that is not NUL-terminated.
///
/// The grid cell and the paste buffer both hand out a fixed region plus a
/// length, so the length is the only safe bound. C read them with `%.*s` and
/// `xstrndup`, which still stopped at an embedded NUL, and that is kept.
pub(super) fn bounded_value(data: &[u8], size: usize) -> BString {
    literal_value(c_string_bytes(&data[..size]))
}

/// A list a callback joined itself: empty means the key is absent, which is how
/// C distinguished an empty list from an empty string.
pub(super) fn nonempty_value(buffer: &[u8]) -> Option<BString> {
    if buffer.is_empty() {
        None
    } else {
        Some(literal_value(buffer))
    }
}

/// One list value a callback joins item by item, the old per-item `xrealloc`
/// scratch buffer.
///
/// C regrew one C buffer at every item and asked for exactly the joined bytes
/// plus the byte it kept for the terminator, so a refused growth reported that
/// size. Both facts are kept: the bytes are owned here rather than handed to C,
/// and a refused growth still ends the process under `xreallocarray`'s own
/// diagnostic instead of aborting inside the allocator.
pub(super) struct JoinedValue {
    joined: Vec<u8>,
}

impl JoinedValue {
    pub(super) fn new() -> Self {
        Self {
            joined: Vec::new(),
        }
    }

    /// Appends `pieces` as one item's step of the walk, first reserving the size
    /// C asked for there: everything joined afterwards, plus the terminator's
    /// byte. A callback that spends that byte on a trailing separator asks for
    /// the same size C did, because the separator is one of its pieces.
    pub(super) fn append(&mut self, pieces: &[&[u8]]) {
        let appended: usize = pieces
            .iter()
            .map(|piece| piece.len())
            .sum();
        let requested = self
            .joined
            .len()
            + appended
            + 1;
        if self
            .joined
            .try_reserve_exact(appended + 1)
            .is_err()
        {
            // `errno` is the refused allocation's, as it was when `reallocarray`
            // returned NULL under C.
            crate::fatal!(nix::errno::Errno::ENOMEM, "xreallocarray: allocating {} bytes", requested);
        }
        for piece in pieces {
            self.joined
                .extend_from_slice(piece);
        }
    }

    pub(super) fn into_value(self) -> BString {
        self.joined
            .into()
    }

    /// The joined value with its trailing separator replaced by the terminator,
    /// C's overwrite of the separator it had appended after the last item.
    ///
    /// Only for a non-empty walk, which the empty list's own value covers.
    pub(super) fn into_value_over_trailing_separator(mut self) -> BString {
        self.joined
            .pop();
        self.into_value()
    }
}

pub(super) fn reallocated_value(mut bytes: Vec<u8>) -> CString {
    let visible = c_string_bytes(&bytes).len();
    bytes.truncate(visible);
    let size = bytes.len() + 1;
    // CString boxes the vector and may shrink spare capacity infallibly. Keep
    // an already exact allocation, or make the final copy explicitly fallible.
    if bytes.capacity() != size {
        let mut exact = Vec::new();
        if exact
            .try_reserve_exact(size)
            .is_err()
        {
            crate::fatal!(nix::errno::Errno::ENOMEM, "xreallocarray: allocating {} bytes", size);
        }
        exact.extend_from_slice(&bytes);
        bytes = exact;
    }
    bytes.push(0);
    CString::from_vec_with_nul(bytes).expect("the value was cut at the first NUL")
}
