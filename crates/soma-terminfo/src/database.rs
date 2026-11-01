//! Client-side terminfo snapshots. No parser state crosses the identify IPC.
//!
//! Search and setup policy is adapted from ncurses 6.6 `db_iterator.c`,
//! `read_entry.c`, `lib_setup.c`, and `name_match.c`; no native implementation is linked.
//! Copyright 2018-2024,2025 Thomas E. Dickey
//! Copyright 2006-2016,2017 Free Software Foundation, Inc. (db_iterator.c)
//! Copyright 1998-2016,2017 Free Software Foundation, Inc. (read_entry.c, lib_setup.c)
//! Copyright 2020-2024,2025 Thomas E. Dickey (name_match.c)
//! Copyright 1998-2013,2016 Free Software Foundation, Inc. (name_match.c)

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::{env, str};

use bstr::BString;
use rustix::fs as rustix_fs;
use soma_text::base64;
use terminfokit::{
    BooleanState, CapabilityKind, CapabilityState, CapabilityValueRef, Entry, ExtendedKind, ExtendedValue,
    NameNamespace, binary, caps,
};

// These are data paths from the frozen Linux configuration, not native libraries.
const DEFAULT_DIRECTORY: &str = "/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/share/terminfo";
const DEFAULT_DIRECTORIES: [&str; 4] =
    [DEFAULT_DIRECTORY, "/etc/terminfo", "/lib/terminfo", "/usr/share/terminfo"];
const MAX_ENTRY_SIZE: usize = 32768;

/// Owned decoded client-side terminfo entry behind Soma's typed capability-query adapter.
/// Preserves raw capability bytes and exposes no decoder state through identify IPC; name metadata
/// may be normalized in the temporary input copy but never in the source database or capability values.
///
/// # Examples
///
/// ```
/// use soma_terminfo::database::{Database, load};
///
/// let database: Database = load(b"xterm").expect("xterm database");
/// assert_eq!(database.flag("am"), Some(true));
/// ```
pub struct Database(Entry);

/// Why [`load`] found no usable entry, in the three cases ncurses `setupterm()` distinguishes.
/// Names keep their raw bytes; the caller turns each case into its own user-visible error.
///
/// # Examples
///
/// ```
/// use soma_terminfo::database::{LoadError, load};
///
/// let Err(LoadError::Missing {
///     name,
/// }) = load(b"bad/name")
/// else {
///     panic!("invalid name must be rejected");
/// };
/// assert_eq!(name.as_slice(), b"bad/name");
/// ```
#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// A hardcopy entry, or a "generic" one that can position the cursor and clear the screen.
    Hardcopy {
        /// Raw requested terminal name, retained for the caller's diagnostic.
        name: BString,
    },
    /// An invalid name, or a database exists but holds no usable entry for the name.
    Missing {
        /// Raw requested terminal name, even when it was rejected before lookup.
        name: BString,
    },
    /// No database could supply the name at all.
    NoDatabase,
}

impl Database {
    /// Looks up an ASCII short capability name of the requested kind, preferring the standard table.
    /// Extended values are adapted by kind; missing or cancelled nonboolean values return `None`.
    /// Standard absent states and false boolean states remain represented for typed callers.
    fn query(&self, name: &str, kind: CapabilityKind) -> Option<CapabilityValueRef<'_>> {
        if let Some(id) = caps::lookup_all(NameNamespace::Short, name)
            .into_iter()
            .find(|id| id.kind() == kind)
        {
            return Some(
                self.0
                    .capability(id),
            );
        }
        let extended = self
            .0
            .extended()
            .iter()
            .find(|cap| {
                cap.name() == name
                    && matches!(
                        (cap.kind(), kind),
                        (ExtendedKind::Boolean, CapabilityKind::Boolean)
                            | (ExtendedKind::Number, CapabilityKind::Number)
                            | (ExtendedKind::String, CapabilityKind::String)
                    )
            })?;
        match (kind, extended.state()) {
            (CapabilityKind::Boolean, state) => Some(CapabilityValueRef::Boolean(
                if matches!(state, CapabilityState::Value(ExtendedValue::Boolean)) {
                    BooleanState::Set
                } else {
                    BooleanState::Absent
                },
            )),
            (_, CapabilityState::Value(ExtendedValue::Number(number))) => {
                Some(CapabilityValueRef::Number(CapabilityState::Value(*number)))
            }
            (_, CapabilityState::Value(ExtendedValue::String(bytes))) => {
                Some(CapabilityValueRef::String(CapabilityState::Value(bytes)))
            }
            _ => None,
        }
    }

    /// Queries an ASCII boolean capability; absent/cancelled known flags are false, unknown names are `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_terminfo::database::load;
    ///
    /// let database = load(b"xterm").expect("xterm database");
    /// assert_eq!(database.flag("am"), Some(true));
    /// assert_eq!(database.flag("unknown-flag"), None);
    /// ```
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.query(name, CapabilityKind::Boolean)? {
            CapabilityValueRef::Boolean(value) => Some(value == BooleanState::Set),
            _ => None,
        }
    }

    /// Queries an ASCII numeric capability, returning `None` for unknown, absent or cancelled values.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_terminfo::database::load;
    ///
    /// let database = load(b"xterm").expect("xterm database");
    /// assert!(
    ///     database
    ///         .number("cols")
    ///         .is_some_and(|columns| columns > 0)
    /// );
    /// assert_eq!(database.number("unknown-number"), None);
    /// ```
    pub fn number(&self, name: &str) -> Option<i32> {
        match self.query(name, CapabilityKind::Number)? {
            CapabilityValueRef::Number(CapabilityState::Value(value)) => Some(value.get()),
            _ => None,
        }
    }

    /// Borrows raw string capability bytes; unknown, absent or cancelled values return `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_terminfo::database::load;
    ///
    /// let database = load(b"xterm").expect("xterm database");
    /// assert_eq!(database.string("cup"), Some(b"\x1b[%i%p1%d;%p2%dH".as_slice()));
    /// assert_eq!(database.string("unknown-string"), None);
    /// ```
    pub fn string(&self, name: &str) -> Option<&[u8]> {
        match self.query(name, CapabilityKind::String)? {
            CapabilityValueRef::String(CapabilityState::Value(value)) => Some(value),
            _ => None,
        }
    }

    /// Applies fixed ncurses `setupterm()` generic/hardcopy rejection rules to the decoded entry.
    /// Returns the owned entry unchanged when usable, otherwise the name-bearing hardcopy or missing error.
    fn usable(self, name: &[u8]) -> Result<Self, LoadError> {
        let hardcopy = if self.flag("gn") == Some(true) {
            // setupterm uses its hardcopy error code for this historical "not really generic" case.
            let has_cursor = self
                .string("cup")
                .is_some()
                || (self
                    .string("cud1")
                    .is_some()
                    && self
                        .string("home")
                        .is_some());
            has_cursor
                && self
                    .string("clear")
                    .is_some()
        } else if self.flag("hc") == Some(true) {
            true
        } else {
            return Ok(self);
        };
        let name = BString::from(name);
        Err(if hardcopy {
            LoadError::Hardcopy {
                name,
            }
        } else {
            LoadError::Missing {
                name,
            }
        })
    }
}

/// Loads a client terminal using TERMINFO, HOME/.terminfo, TERMINFO_DIRS and frozen default paths.
/// Adapts ncurses 6.6 search/setup policy; performs environment and filesystem I/O, also accepting
/// inline entries. Returns no-database, missing-entry or hardcopy errors without native ncurses calls.
///
/// # Examples
///
/// ```
/// use soma_terminfo::database::{LoadError, load};
///
/// for name in [b"".as_slice(), b"bad/name"] {
///     assert!(matches!(load(name), Err(LoadError::Missing { .. })));
/// }
/// assert!(matches!(load(&[b'x'; 513]), Err(LoadError::NoDatabase)));
/// ```
pub fn load(name: &[u8]) -> Result<Database, LoadError> {
    // The fixed ncurses build enables ROOT_ENVIRON and SETUID_ENVIRON:
    // use_terminfo_vars() is unconditional, not an AT_SECURE policy decision.
    load_paths(name, &search_paths(env::var_os("TERMINFO"), env::var_os("HOME"), env::var_os("TERMINFO_DIRS")))
}

/// Builds the fixed ncurses search order from supplied environment values, preserving raw OS bytes.
/// Splits colon lists except encoding prefixes, substitutes the default directory for empty fields,
/// removes ncurses-ignored whitespace/continuations and deduplicates paths without reading files.
fn search_paths(terminfo: Option<OsString>, home: Option<OsString>, dirs: Option<OsString>) -> Vec<OsString> {
    let home = home.map(|mut path| {
        path.push("/.terminfo");
        path
    });
    let mut result = Vec::new();
    for value in [terminfo, home, dirs]
        .into_iter()
        .flatten()
        .chain(DEFAULT_DIRECTORIES.map(OsString::from))
        .filter(|value| !value.is_empty())
    {
        let bytes = value.as_bytes();
        let mut start = 0;
        for end in 0..=bytes.len() {
            if end != bytes.len()
                && (bytes[end] != b':' || (end - start == 3 && inline_encoding(&bytes[start..]).is_some()))
            {
                continue;
            }
            let mut path = Vec::new();
            for (i, &byte) in bytes[start..end]
                .iter()
                .enumerate()
            {
                if byte != b'\n' && byte != b'\t' && !(byte == b'\\' && bytes.get(start + i + 1) == Some(&b'\n'))
                {
                    path.push(byte);
                }
            }
            let path = if start == end {
                OsString::from(DEFAULT_DIRECTORY)
            } else {
                OsString::from_vec(path)
            };
            if !result.contains(&path) {
                result.push(path);
            }
            start = end + 1;
        }
    }
    result
}

/// Recognizes an inline `hex:` or `b64:` prefix without validating its payload; other inputs return `None`.
fn inline_encoding(bytes: &[u8]) -> Option<&[u8]> {
    match bytes.get(..4) {
        Some(prefix @ (b"hex:" | b"b64:")) => Some(prefix),
        _ => None,
    }
}

/// Decodes a bounded inline terminfo entry without interpreting its binary sections.
/// Accepts both ncurses Base64 alphabets; invalid encoding, malformed payload or size excess is `None`.
fn decode_inline(bytes: &[u8]) -> Option<Vec<u8>> {
    let prefix = inline_encoding(bytes)?;
    let payload = &bytes[4..];
    if prefix == b"hex:" {
        let (pairs, remainder) = payload.as_chunks::<2>();
        if !remainder.is_empty() || pairs.len() > MAX_ENTRY_SIZE {
            return None;
        }
        pairs
            .iter()
            .map(|pair| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok())
            .collect()
    } else {
        if payload.len() > MAX_ENTRY_SIZE.div_ceil(3) * 4
            || !payload
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"+/=-_".contains(b))
        {
            return None;
        }
        // ncurses writes URL-safe quickdumps but accepts both Base64 alphabets.
        let standard: Vec<_> = payload
            .iter()
            .map(|&byte| match byte {
                b'-' => b'+',
                b'_' => b'/',
                other => other,
            })
            .collect();
        // An embedded NUL rejected the payload before; keep that instead of truncating at it.
        if standard.contains(&0) {
            return None;
        }
        let mut output = vec![0; MAX_ENTRY_SIZE];
        let length = base64::b64_pton(&standard, &mut output)?;
        output.truncate(length);
        Some(output)
    }
}

/// Matches a whole raw-byte terminal name within a NUL/pipe-delimited inline names section.
/// Follows ncurses `name_match()` boundaries without imposing UTF-8 validation or prefix matches.
fn inline_name_matches(mut names: &[u8], name: &[u8]) -> bool {
    // Match ncurses' byte-wise name_match, including its delimiter/end boundary.
    while !names.is_empty() && names[0] != 0 {
        let mut matched = 0;
        while matched < name.len() && names.get(matched) == Some(&name[matched]) {
            matched += 1;
        }
        names = &names[matched..];
        if matched == name.len() && matches!(names.first(), None | Some(0 | b'|')) {
            return true;
        }
        let Some(end) = names
            .iter()
            .position(|&byte| byte == 0 || byte == b'|')
        else {
            return false;
        };
        if names[end] == 0 {
            return false;
        }
        names = &names[end + 1..];
    }
    false
}

/// Normalizes only unused non-ASCII extended-name metadata in the owned decoder input copy.
/// Returns `None` for invalid section bounds/alignment. Value-owned bytes, including aliases into
/// the names area, are never rewritten; the binary decoder still performs full entry validation.
fn normalize_extended_names(bytes: &mut [u8]) -> Option<()> {
    // Locate only the extended names metadata; the decoder still validates the entry.
    let number_width = match bytes.get(..2)? {
        b"\x1a\x01" => 2,
        b"\x1e\x02" => 4,
        _ => return None,
    };
    let count = |at: usize| -> Option<usize> {
        let word = bytes.get(at..at + 2)?;
        usize::try_from(i16::from_le_bytes([word[0], word[1]])).ok()
    };
    let align = |at: usize| -> Option<usize> {
        let padding = at % 2;
        if padding != 0 && bytes.get(at) != Some(&0) {
            return None;
        }
        Some(at + padding)
    };
    let standard_end =
        align(12 + count(2)? + count(4)?)? + count(6)? * number_width + count(8)? * 2 + count(10)?;
    if standard_end == bytes.len() {
        return Some(());
    }
    let extended = align(standard_end)?;
    if extended == bytes.len() {
        return Some(());
    }
    let booleans = count(extended)?;
    let numbers = count(extended + 2)?;
    let strings = count(extended + 4)?;
    let table_size = count(extended + 8)?;
    let value_offsets = align(extended + 10 + booleans)? + numbers * number_width;
    let offsets_end = value_offsets + strings * 2;
    let names = booleans + numbers + strings;
    let table_start = offsets_end + names * 2;
    let table_end = table_start + table_size;
    if table_end != bytes.len() {
        return None;
    }
    let table = bytes.get(table_start..table_end)?;
    let mut value_owned = vec![false; table.len()];
    let mut name_base = 0usize;
    for word in bytes
        .get(value_offsets..offsets_end)?
        .as_chunks::<2>()
        .0
    {
        let offset = i16::from_le_bytes([word[0], word[1]]);
        if matches!(offset, -1 | -2) {
            continue;
        }
        let start = usize::try_from(offset).ok()?;
        let length = table
            .get(start..)?
            .iter()
            .position(|&byte| byte == 0)?
            + 1;
        value_owned
            .get_mut(start..start + length)?
            .fill(true);
        name_base += length;
    }
    table.get(name_base..)?;
    // Value offsets may alias the names area. Never rewrite value-owned bytes:
    // an overlapping invalid name remains invalid rather than corrupting output.
    for (byte, occupied) in bytes
        .get_mut(table_start..table_end)?
        .iter_mut()
        .zip(value_owned)
        .skip(name_base)
    {
        if !occupied && !byte.is_ascii() {
            // DEL cannot collide with a name in Soma's printable ASCII query table.
            *byte = 0x7f;
        }
    }
    Some(())
}

/// Tries ordered inline/filesystem candidates and validates the first decodable entry for use.
/// Uses the frozen Linux first-byte directory layout, regular nonblocking files and bounded reads;
/// bad candidates are skipped. Invalid names or missing entries yield typed terminfo errors, with
/// no-database distinguished from an existing database lacking a usable candidate.
///
/// # Errors
/// Returns no-database, missing-entry or hardcopy errors under the fixed ncurses lookup policy.
fn load_paths(name: &[u8], paths: &[OsString]) -> Result<Database, LoadError> {
    // Step 1: reject invalid terminal names before probing any inline or filesystem database.
    if name.len() > 512 {
        return Err(LoadError::NoDatabase);
    }
    if name.is_empty() || name == b"." || name == b".." || name.contains(&b'/') || name.contains(&b':') {
        return Err(LoadError::Missing {
            name: BString::from(name),
        });
    }
    let mut database_exists = false;
    // Step 2: try candidates in configured order, retaining whether a database existed for the final error.
    for root in paths {
        let inline = inline_encoding(root.as_bytes()).is_some();
        let mut bytes = if inline {
            database_exists = true;
            let Some(bytes) = decode_inline(root.as_bytes()) else {
                continue;
            };
            bytes
        } else {
            let Ok(metadata) = fs::metadata(root) else {
                continue;
            };
            if !metadata.is_dir() && !(metadata.is_file() && metadata.len() != 0) {
                continue;
            }
            database_exists = true;
            let Some(bytes) = read_file_candidate(root, name) else {
                continue;
            };
            bytes
        };
        // Step 3: validate raw names before surrogate normalization, then decode and apply setupterm policy.
        let Some(header) = bytes.get(..12) else {
            continue;
        };
        let names_len = usize::from(u16::from_le_bytes([header[2], header[3]]));
        if names_len < 2 {
            continue;
        }
        let Some(names) = bytes.get_mut(12..12 + names_len) else {
            continue;
        };
        if names.last() != Some(&0) || (inline && !inline_name_matches(names, name)) {
            continue;
        }
        // Soma never consumes the decoder's names metadata. Preserve byte-wise inline
        // matching above, then use an equal-length surrogate only in this owned copy.
        // This avoids imposing UTF-8/text-name validation on a byte-format database,
        // without shifting any capability section or modifying capability values.
        names[..names_len - 1].fill(b'x');
        if normalize_extended_names(&mut bytes).is_none() {
            continue;
        }
        let Ok(document) = binary::decode_with(
            &bytes,
            terminfokit::DecodeOptions::new()
                .with_limits(terminfokit::BinaryLimits::standard().with_max_input(MAX_ENTRY_SIZE)),
        ) else {
            continue;
        };
        let entry = document.into_entry();
        return Database(entry).usable(name);
    }
    Err(if database_exists {
        LoadError::Missing {
            name: BString::from(name),
        }
    } else {
        LoadError::NoDatabase
    })
}

/// Filesystem-candidate phase of ncurses `_nc_read_tic_entry()` for the fixed first-byte directory layout.
/// Opens nonblocking, accepts only regular files and bounds reads; failed candidates remain skippable.
///
/// # Panics
/// `name` must be nonempty, as validated by `load_paths()` before filesystem lookup.
fn read_file_candidate(root: &OsStr, name: &[u8]) -> Option<Vec<u8>> {
    let path = Path::new(root)
        .join(OsStr::from_bytes(&name[..1]))
        .join(OsStr::from_bytes(name));
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(rustix_fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .ok()?;
    if !file
        .metadata()
        .is_ok_and(|metadata| metadata.is_file())
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_ENTRY_SIZE as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::process;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use soma_test_harness::child_test;
    use terminfokit::{CapabilityId, Lookup};

    use super::*;

    macro_rules! cap {
        ($kind:ident, $name:literal) => {
            match caps::lookup(NameNamespace::Short, $name) {
                Lookup::Found(CapabilityId::$kind(cap)) => cap,
                result => panic!("unexpected capability metadata: {result:?}"),
            }
        };
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("soma-terminfo-loader-{}-{timestamp}-{id}", process::id()));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn write(&self, root: &str, name: &str, bytes: &[u8]) -> OsString {
            let root = self
                .0
                .join(root);
            let path = root
                .join(&name[..1])
                .join(name);
            fs::create_dir_all(
                path.parent()
                    .unwrap(),
            )
            .unwrap();
            fs::write(path, bytes).unwrap();
            root.into_os_string()
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn entry() -> Entry {
        let mut entry = Entry::builder("soma-test")
            .unwrap()
            .alias("soma-alias")
            .unwrap()
            .description("legacy description")
            .unwrap()
            .build();
        entry
            .set_number(cap!(Number, "colors"), 256)
            .unwrap();
        entry
            .set_string(cap!(String, "clear"), b"\x1b[H\x1b[2J")
            .unwrap();
        entry
            .set_string(cap!(String, "cup"), b"\x1b[%i%p1%d;%p2%dH")
            .unwrap();
        entry
            .set_extended("AX", ExtendedValue::Boolean)
            .unwrap();
        entry
            .set_extended("U8", ExtendedValue::Number(terminfokit::Number::new(1).unwrap()))
            .unwrap();
        entry
            .set_extended("Ms", ExtendedValue::String(b"\x80\xffA".to_vec()))
            .unwrap();
        entry
    }

    fn inline(entry: &Entry) -> OsString {
        hex_transport(
            &entry
                .to_bytes()
                .unwrap(),
        )
    }

    fn hex_transport(bytes: &[u8]) -> OsString {
        OsString::from(format!(
            "hex:{}",
            bytes
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ))
    }

    mod inline_hex {
        use super::*;

        /// Given byte pairs, when decoded, then mixed-case hex preserves every byte.
        #[test]
        fn decodes_pairs_without_truncating_nuls_or_non_utf8() {
            // Given
            let encoded = b"hex:00aBff80";
            // When
            let decoded = decode_inline(encoded);
            // Then
            assert_eq!(decoded, Some(vec![0, 0xab, 0xff, 0x80]));
        }

        /// Given incomplete or invalid pairs, when decoded, then no partial result escapes.
        #[test]
        fn rejects_odd_lengths_and_invalid_pairs() {
            // Given
            for encoded in [b"hex:0".as_slice(), b"hex:001", b"hex:00xz", b"hex:\xff0"] {
                // When / Then
                assert_eq!(decode_inline(encoded), None, "{encoded:?}");
            }
            assert_eq!(decode_inline(b"hex:"), Some(Vec::new()));
        }
    }

    #[test]
    fn lookup_preserves_types_missing_flags_cancelled_values_and_raw_bytes() {
        let mut entry = entry();
        entry.cancel_boolean(cap!(Boolean, "am"));
        entry.cancel_string(cap!(String, "bel"));
        entry
            .cancel_extended("RGB", ExtendedKind::Boolean)
            .unwrap();
        let database = load_paths(b"soma-test", &[inline(&entry)])
            .ok()
            .unwrap();
        assert_eq!(database.flag("am"), Some(false));
        assert_eq!(database.flag("bce"), Some(false));
        assert_eq!(database.flag("AX"), Some(true));
        assert_eq!(database.flag("RGB"), Some(false));
        assert_eq!(database.flag("unlisted"), None);
        assert_eq!(database.flag("colors"), None);
        assert_eq!(database.number("colors"), Some(256));
        assert_eq!(database.number("U8"), Some(1));
        assert_eq!(database.number("AX"), None);
        assert_eq!(database.string("bel"), None);
        assert_eq!(database.string("Ms"), Some(b"\x80\xffA".as_slice()));
    }

    #[test]
    fn aliases_symlinks_filename_copies_and_corrupt_first_candidate() {
        let directory = Directory::new();
        let bytes = entry()
            .to_bytes()
            .unwrap();
        let first = directory.write("first", "soma-test", b"not terminfo");
        let second = directory.write("second", "soma-test", &bytes);
        symlink("soma-test", Path::new(&second).join("s/soma-link")).unwrap();
        fs::write(Path::new(&second).join("s/soma-copy"), &bytes).unwrap();
        for name in [b"soma-test", b"soma-link", b"soma-copy"] {
            assert_eq!(
                load_paths(name, &[first.clone(), second.clone()])
                    .ok()
                    .unwrap()
                    .number("colors"),
                Some(256)
            );
        }
        assert!(load_paths(b"soma-alias", &[inline(&entry())]).is_ok());
        assert!(
            load_paths(b"soma-copy", &[inline(&entry())])
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
    }

    #[test]
    fn search_order_and_empty_components_match_fixed_configuration() {
        let paths =
            search_paths(Some("/explicit".into()), Some("/home/user".into()), Some("/first::/last".into()));
        assert_eq!(
            &paths[..5],
            ["/explicit", "/home/user/.terminfo", "/first", DEFAULT_DIRECTORY, "/last"].map(OsString::from)
        );
        assert_eq!(
            paths
                .iter()
                .filter(|p| *p == DEFAULT_DIRECTORY)
                .count(),
            1
        );
        let inline = inline(&entry());
        let paths = search_paths(Some(inline.clone()), None, None);
        assert_eq!(paths[0], inline);
        let paths = search_paths(None, Some(OsString::new()), None);
        assert_eq!(paths[0], "/.terminfo");
    }

    #[test]
    fn failure_classes_and_generic_hardcopy_order_match_setupterm() {
        let directory = Directory::new();
        assert!(
            load_paths(
                b"missing",
                &[directory
                    .0
                    .join("absent")
                    .into_os_string()]
            )
            .is_err_and(|error| matches!(error, LoadError::NoDatabase))
        );
        assert!(
            load_paths(
                b"missing",
                &[directory
                    .0
                    .clone()
                    .into_os_string()]
            )
            .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        let mut hardcopy = entry();
        hardcopy.set_boolean(cap!(Boolean, "hc"));
        assert!(
            load_paths(b"soma-test", &[inline(&hardcopy)])
                .is_err_and(|error| matches!(error, LoadError::Hardcopy { .. }))
        );
        let mut generic = entry();
        generic.set_boolean(cap!(Boolean, "gn"));
        assert!(
            load_paths(b"soma-test", &[inline(&generic)])
                .is_err_and(|error| matches!(error, LoadError::Hardcopy { .. }))
        );
        generic.remove_string(cap!(String, "cup"));
        assert!(
            load_paths(b"soma-test", &[inline(&generic)])
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        for name in [b"".as_slice(), b".", b"..", b"path/name", b"bad:name"] {
            assert!(load_paths(name, &[]).is_err_and(|error| matches!(error, LoadError::Missing { .. })));
        }
        assert!(load_paths(&[b'x'; 513], &[]).is_err_and(|error| matches!(error, LoadError::NoDatabase)));
    }

    #[test]
    fn malformed_entries_are_errors_not_panics_and_hex_only_tree_is_not_linux_lookup() {
        use std::slice;
        let directory = Directory::new();
        let invalid_offset = [26, 1, 2, 0, 0, 0, 0, 0, 1, 0, 1, 0, b'x', 0, 100, 0, 0];
        let path = directory.write("db", "soma-test", &invalid_offset);
        assert!(
            load_paths(b"soma-test", slice::from_ref(&path))
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        fs::remove_dir_all(Path::new(&path).join("s")).unwrap();
        fs::create_dir(Path::new(&path).join("73")).unwrap();
        fs::write(
            Path::new(&path).join("73/soma-test"),
            entry()
                .to_bytes()
                .unwrap(),
        )
        .unwrap();
        assert!(
            load_paths(b"soma-test", &[path]).is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        for value in ["hex:", "hex:01", "hex:xyz", "b64:", "b64:!!!", "b64:AAAA"] {
            assert!(
                load_paths(b"soma-test", &[value.into()])
                    .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
            );
        }
    }

    #[test]
    fn inline_base64_and_32_bit_numbers_remain_supported() {
        use soma_text::base64;
        // decode_quickdump permits exactly MAX_ENTRY_SIZE hex bytes, but not one more.
        let maximum = format!("hex:{}", "00".repeat(MAX_ENTRY_SIZE));
        assert_eq!(
            decode_inline(maximum.as_bytes())
                .unwrap()
                .len(),
            MAX_ENTRY_SIZE
        );
        assert!(decode_inline(format!("{maximum}00").as_bytes()).is_none());
        let mut entry = entry();
        entry
            .set_number(cap!(Number, "colors"), 16_777_216)
            .unwrap();
        let bytes = entry
            .to_bytes()
            .unwrap();
        let mut encoded = vec![
            0;
            bytes
                .len()
                .div_ceil(3)
                * 4
                + 1
        ];
        let length = base64::b64_ntop(&bytes, &mut encoded).unwrap();
        assert!(length > 0);
        encoded.truncate(length);
        let mut transport = b"b64:".to_vec();
        transport.extend(encoded);
        let database = load_paths(b"soma-test", &[OsString::from_vec(transport)])
            .ok()
            .unwrap();
        assert_eq!(database.number("colors"), Some(16_777_216));
    }

    #[test]
    fn fixed_infocmp_url_safe_quickdump_is_accepted_in_both_alphabets() {
        let dump = include_str!("../../../tests/fixtures/terminfo-quickdump.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect::<String>();
        assert!(dump.contains('_'));
        for encoded in [
            dump.clone(),
            dump.replace('-', "+")
                .replace('_', "/"),
        ] {
            let database =
                load_paths(b"soma-ti-a", &[encoded.into()]).expect("fixed infocmp -Q2 quickdump must load");
            assert_eq!(database.number("colors"), Some(8));
            assert_eq!(database.string("flash"), Some(b"\x80\xffA".as_slice()));
        }
    }

    #[test]
    fn non_utf8_verbose_names_do_not_reject_otherwise_usable_entries() {
        let directory = Directory::new();
        let mut bytes = entry()
            .to_bytes()
            .unwrap();
        let end = 12 + usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
        bytes[end - 2] = 0xff;
        let path = directory.write("raw-names", "soma-test", &bytes);
        for paths in [vec![path], vec![hex_transport(&bytes)]] {
            let database =
                load_paths(b"soma-test", &paths).expect("names metadata is bytes, not necessarily UTF-8");
            assert_eq!(database.number("colors"), Some(256));
            assert_eq!(database.string("Ms"), Some(b"\x80\xffA".as_slice()));
        }
        assert!(load_paths(b"soma-alias", &[hex_transport(&bytes)]).is_ok());
        // Inline matching must happen against original bytes, not decoder placeholders.
        let raw_description = b"legacy descriptio\xff";
        assert!(load_paths(raw_description, &[hex_transport(&bytes)]).is_ok());
        assert!(
            load_paths(b"legacy descriptio?", &[hex_transport(&bytes)])
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        assert!(
            load_paths(b"x", &[hex_transport(&bytes)])
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
    }

    #[test]
    fn non_utf8_extended_names_do_not_hide_other_capabilities() {
        let directory = Directory::new();
        for colors in [256, 16_777_216] {
            let mut entry = entry();
            entry
                .set_number(cap!(Number, "colors"), colors)
                .unwrap();
            entry
                .set_extended("RawBoolean", ExtendedValue::Boolean)
                .unwrap();
            entry
                .set_extended("RawNumber", ExtendedValue::Number(terminfokit::Number::new(7).unwrap()))
                .unwrap();
            entry
                .set_extended("RawString", ExtendedValue::String(b"\x7f\x80\xffA".to_vec()))
                .unwrap();
            entry
                .cancel_extended("RawCancelled", ExtendedKind::String)
                .unwrap();
            let mut bytes = entry
                .to_bytes()
                .unwrap();
            for name in [b"RawBoolean\0".as_slice(), b"RawNumber\0", b"RawString\0", b"RawCancelled\0"] {
                let at = bytes
                    .windows(name.len())
                    .position(|part| part == name)
                    .unwrap();
                bytes[at + name.len() - 2] = 0xff;
            }
            let path = directory.write(&format!("raw-extended-{colors}"), "soma-test", &bytes);
            for paths in [vec![path], vec![hex_transport(&bytes)]] {
                let database = load_paths(b"soma-test", &paths)
                    .expect("unused raw extended names must not reject an otherwise usable entry");
                assert_eq!(database.number("colors"), Some(colors));
                assert_eq!(database.flag("AX"), Some(true));
                assert_eq!(database.number("U8"), Some(1));
                assert_eq!(database.string("Ms"), Some(b"\x80\xffA".as_slice()));
                assert_eq!(database.string("cup"), Some(b"\x1b[%i%p1%d;%p2%dH".as_slice()));
                assert_eq!(database.flag("RawBoolean"), None);
                assert_eq!(database.number("RawNumber"), None);
                assert_eq!(database.string("RawString"), None);
            }
        }
    }

    #[test]
    fn extended_name_normalization_never_rewrites_aliased_string_values() {
        // One boolean and one string share the raw name byte at table offset 2.
        // The present string has length 1, so the names base is also 2.
        let bytes = vec![
            0x1a, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, b'x', 0, 1, 0, 0, 0, 1, 0, 3, 0, 7, 0, 1, 0, 2, 0, 0, 0, 2,
            0, 0, 0, 0xff, 0, b'M', b's', 0,
        ];
        let mut normalized = bytes.clone();
        normalize_extended_names(&mut normalized).unwrap();
        assert_eq!(normalized, bytes);
        assert!(
            load_paths(b"x", &[hex_transport(&bytes)])
                .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
        );
        for end in 0..bytes.len() {
            assert!(
                load_paths(b"x", &[hex_transport(&bytes[..end])])
                    .is_err_and(|error| matches!(error, LoadError::Missing { .. }))
                    || end == 14
            );
        }
    }
}
