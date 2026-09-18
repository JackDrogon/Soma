use super::*;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use terminfokit::{CapabilityId, Lookup};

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
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!(
                "soma-terminfo-loader-{}-{timestamp}-{id}",
                std::process::id()
            ));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn write(&self, root: &str, name: &str, bytes: &[u8]) -> OsString {
        let root = self.0.join(root);
        let path = root.join(&name[..1]).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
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
    entry.set_number(cap!(Number, "colors"), 256).unwrap();
    entry
        .set_string(cap!(String, "clear"), b"\x1b[H\x1b[2J")
        .unwrap();
    entry
        .set_string(cap!(String, "cup"), b"\x1b[%i%p1%d;%p2%dH")
        .unwrap();
    entry.set_extended("AX", ExtendedValue::Boolean).unwrap();
    entry
        .set_extended(
            "U8",
            ExtendedValue::Number(terminfokit::Number::new(1).unwrap()),
        )
        .unwrap();
    entry
        .set_extended("Ms", ExtendedValue::String(b"\x80\xffA".to_vec()))
        .unwrap();
    entry
}

fn inline(entry: &Entry) -> OsString {
    hex_transport(&entry.to_bytes().unwrap())
}

fn hex_transport(bytes: &[u8]) -> OsString {
    OsString::from(format!(
        "hex:{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

#[test]
fn lookup_preserves_types_missing_flags_cancelled_values_and_raw_bytes() {
    let mut entry = entry();
    entry.cancel_boolean(cap!(Boolean, "am"));
    entry.cancel_string(cap!(String, "bel"));
    entry.cancel_extended("RGB", ExtendedKind::Boolean).unwrap();
    let database = load_paths(c"soma-test", &[inline(&entry)]).ok().unwrap();
    assert_eq!(database.flag(c"am"), Some(false));
    assert_eq!(database.flag(c"bce"), Some(false));
    assert_eq!(database.flag(c"AX"), Some(true));
    assert_eq!(database.flag(c"RGB"), Some(false));
    assert_eq!(database.flag(c"unlisted"), None);
    assert_eq!(database.flag(c"colors"), None);
    assert_eq!(database.number(c"colors"), Some(256));
    assert_eq!(database.number(c"U8"), Some(1));
    assert_eq!(database.number(c"AX"), None);
    assert_eq!(database.string(c"bel"), None);
    assert_eq!(database.string(c"Ms"), Some(b"\x80\xffA".as_slice()));
}

#[test]
fn aliases_symlinks_filename_copies_and_corrupt_first_candidate() {
    let directory = Directory::new();
    let bytes = entry().to_bytes().unwrap();
    let first = directory.write("first", "soma-test", b"not terminfo");
    let second = directory.write("second", "soma-test", &bytes);
    symlink("soma-test", Path::new(&second).join("s/soma-link")).unwrap();
    fs::write(Path::new(&second).join("s/soma-copy"), &bytes).unwrap();
    for name in [c"soma-test", c"soma-link", c"soma-copy"] {
        assert_eq!(
            load_paths(name, &[first.clone(), second.clone()])
                .ok()
                .unwrap()
                .number(c"colors"),
            Some(256)
        );
    }
    assert!(load_paths(c"soma-alias", &[inline(&entry())]).is_ok());
    assert!(matches!(
        load_paths(c"soma-copy", &[inline(&entry())]),
        Err(LoadError::Missing)
    ));
}

#[test]
fn search_order_and_empty_components_match_fixed_configuration() {
    let paths = search_paths(
        Some("/explicit".into()),
        Some("/home/user".into()),
        Some("/first::/last".into()),
    );
    assert_eq!(
        &paths[..5],
        [
            "/explicit",
            "/home/user/.terminfo",
            "/first",
            DEFAULT_DIRECTORY,
            "/last"
        ]
        .map(OsString::from)
    );
    assert_eq!(paths.iter().filter(|p| *p == DEFAULT_DIRECTORY).count(), 1);
    let inline = inline(&entry());
    let paths = search_paths(Some(inline.clone()), None, None);
    assert_eq!(paths[0], inline);
    let paths = search_paths(None, Some(OsString::new()), None);
    assert_eq!(paths[0], "/.terminfo");
}

#[test]
fn failure_classes_and_generic_hardcopy_order_match_setupterm() {
    let directory = Directory::new();
    assert!(matches!(
        load_paths(c"missing", &[directory.0.join("absent").into_os_string()]),
        Err(LoadError::NoDatabase)
    ));
    assert!(matches!(
        load_paths(c"missing", &[directory.0.clone().into_os_string()]),
        Err(LoadError::Missing)
    ));
    let mut hardcopy = entry();
    hardcopy.set_boolean(cap!(Boolean, "hc"));
    assert!(matches!(
        load_paths(c"soma-test", &[inline(&hardcopy)]),
        Err(LoadError::Hardcopy)
    ));
    let mut generic = entry();
    generic.set_boolean(cap!(Boolean, "gn"));
    assert!(matches!(
        load_paths(c"soma-test", &[inline(&generic)]),
        Err(LoadError::Hardcopy)
    ));
    generic.remove_string(cap!(String, "cup"));
    assert!(matches!(
        load_paths(c"soma-test", &[inline(&generic)]),
        Err(LoadError::Missing)
    ));
    for name in [c"", c".", c"..", c"path/name", c"bad:name"] {
        assert!(matches!(load_paths(name, &[]), Err(LoadError::Missing)));
    }
    assert!(matches!(
        load_paths(&CString::new(vec![b'x'; 513]).unwrap(), &[]),
        Err(LoadError::NoDatabase)
    ));
}

#[test]
fn malformed_entries_are_errors_not_panics_and_hex_only_tree_is_not_linux_lookup() {
    let directory = Directory::new();
    let invalid_offset = [26, 1, 2, 0, 0, 0, 0, 0, 1, 0, 1, 0, b'x', 0, 100, 0, 0];
    let path = directory.write("db", "soma-test", &invalid_offset);
    assert!(matches!(
        load_paths(c"soma-test", &[path.clone()]),
        Err(LoadError::Missing)
    ));
    fs::remove_dir_all(Path::new(&path).join("s")).unwrap();
    fs::create_dir(Path::new(&path).join("73")).unwrap();
    fs::write(
        Path::new(&path).join("73/soma-test"),
        entry().to_bytes().unwrap(),
    )
    .unwrap();
    assert!(matches!(
        load_paths(c"soma-test", &[path]),
        Err(LoadError::Missing)
    ));
    for value in ["hex:", "hex:01", "hex:xyz", "b64:", "b64:!!!", "b64:AAAA"] {
        assert!(matches!(
            load_paths(c"soma-test", &[value.into()]),
            Err(LoadError::Missing)
        ));
    }
}

#[test]
fn inline_base64_and_32_bit_numbers_remain_supported() {
    // decode_quickdump permits exactly MAX_ENTRY_SIZE hex bytes, but not one more.
    let maximum = format!("hex:{}", "00".repeat(MAX_ENTRY_SIZE));
    assert_eq!(
        decode_inline(maximum.as_bytes()).unwrap().len(),
        MAX_ENTRY_SIZE
    );
    assert!(decode_inline(format!("{maximum}00").as_bytes()).is_none());
    let mut entry = entry();
    entry
        .set_number(cap!(Number, "colors"), 16_777_216)
        .unwrap();
    let bytes = entry.to_bytes().unwrap();
    let mut encoded = vec![0; bytes.len().div_ceil(3) * 4 + 1];
    let length = unsafe {
        crate::platform::libc_bindings::__b64_ntop(
            bytes.as_ptr(),
            bytes.len(),
            encoded.as_mut_ptr().cast(),
            encoded.len(),
        )
    };
    assert!(length > 0);
    encoded.truncate(length as usize);
    let mut transport = b"b64:".to_vec();
    transport.extend(encoded);
    let database = load_paths(c"soma-test", &[OsString::from_vec(transport)])
        .ok()
        .unwrap();
    assert_eq!(database.number(c"colors"), Some(16_777_216));
}

#[test]
fn fixed_infocmp_url_safe_quickdump_is_accepted_in_both_alphabets() {
    let dump = include_str!("../../../tests/fixtures/terminfo-quickdump.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect::<String>();
    assert!(dump.contains('_'));
    for encoded in [dump.clone(), dump.replace('-', "+").replace('_', "/")] {
        let database = load_paths(c"soma-ti-a", &[encoded.into()])
            .ok()
            .expect("fixed infocmp -Q2 quickdump must load");
        assert_eq!(database.number(c"colors"), Some(8));
        assert_eq!(database.string(c"flash"), Some(b"\x80\xffA".as_slice()));
    }
}

#[test]
fn non_utf8_verbose_names_do_not_reject_otherwise_usable_entries() {
    let directory = Directory::new();
    let mut bytes = entry().to_bytes().unwrap();
    let end = 12 + usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
    bytes[end - 2] = 0xff;
    let path = directory.write("raw-names", "soma-test", &bytes);
    for paths in [vec![path], vec![hex_transport(&bytes)]] {
        let database = load_paths(c"soma-test", &paths)
            .ok()
            .expect("names metadata is bytes, not necessarily UTF-8");
        assert_eq!(database.number(c"colors"), Some(256));
        assert_eq!(database.string(c"Ms"), Some(b"\x80\xffA".as_slice()));
    }
    assert!(load_paths(c"soma-alias", &[hex_transport(&bytes)]).is_ok());
    // Inline matching must happen against original bytes, not decoder placeholders.
    let raw_description = CString::new(b"legacy descriptio\xff".as_slice()).unwrap();
    assert!(load_paths(&raw_description, &[hex_transport(&bytes)]).is_ok());
    assert!(matches!(
        load_paths(c"legacy descriptio?", &[hex_transport(&bytes)]),
        Err(LoadError::Missing)
    ));
    assert!(matches!(
        load_paths(c"x", &[hex_transport(&bytes)]),
        Err(LoadError::Missing)
    ));
}

#[test]
fn non_utf8_extended_names_do_not_hide_other_capabilities() {
    let directory = Directory::new();
    for colors in [256, 16_777_216] {
        let mut entry = entry();
        entry.set_number(cap!(Number, "colors"), colors).unwrap();
        entry
            .set_extended("RawBoolean", ExtendedValue::Boolean)
            .unwrap();
        entry
            .set_extended(
                "RawNumber",
                ExtendedValue::Number(terminfokit::Number::new(7).unwrap()),
            )
            .unwrap();
        entry
            .set_extended(
                "RawString",
                ExtendedValue::String(b"\x7f\x80\xffA".to_vec()),
            )
            .unwrap();
        entry
            .cancel_extended("RawCancelled", ExtendedKind::String)
            .unwrap();
        let mut bytes = entry.to_bytes().unwrap();
        for name in [
            b"RawBoolean\0".as_slice(),
            b"RawNumber\0",
            b"RawString\0",
            b"RawCancelled\0",
        ] {
            let at = bytes
                .windows(name.len())
                .position(|part| part == name)
                .unwrap();
            bytes[at + name.len() - 2] = 0xff;
        }
        let path = directory.write(&format!("raw-extended-{colors}"), "soma-test", &bytes);
        for paths in [vec![path], vec![hex_transport(&bytes)]] {
            let database = load_paths(c"soma-test", &paths)
                .ok()
                .expect("unused raw extended names must not reject an otherwise usable entry");
            assert_eq!(database.number(c"colors"), Some(colors));
            assert_eq!(database.flag(c"AX"), Some(true));
            assert_eq!(database.number(c"U8"), Some(1));
            assert_eq!(database.string(c"Ms"), Some(b"\x80\xffA".as_slice()));
            assert_eq!(
                database.string(c"cup"),
                Some(b"\x1b[%i%p1%d;%p2%dH".as_slice())
            );
            assert_eq!(database.flag(c"RawBoolean"), None);
            assert_eq!(database.number(c"RawNumber"), None);
            assert_eq!(database.string(c"RawString"), None);
        }
    }
}

#[test]
fn extended_name_normalization_never_rewrites_aliased_string_values() {
    // One boolean and one string share the raw name byte at table offset 2.
    // The present string has length 1, so the names base is also 2.
    let bytes = vec![
        0x1a, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, b'x', 0, 1, 0, 0, 0, 1, 0, 3, 0, 7, 0, 1, 0, 2, 0,
        0, 0, 2, 0, 0, 0, 0xff, 0, b'M', b's', 0,
    ];
    let mut normalized = bytes.clone();
    normalize_extended_names(&mut normalized).unwrap();
    assert_eq!(normalized, bytes);
    assert!(matches!(
        load_paths(c"x", &[hex_transport(&bytes)]),
        Err(LoadError::Missing)
    ));
    for end in 0..bytes.len() {
        assert!(
            matches!(
                load_paths(c"x", &[hex_transport(&bytes[..end])]),
                Err(LoadError::Missing)
            ) || end == 14
        );
    }
}
