use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const INVENTORY_SOURCE: &str = include_str!("fixtures/libc_bindings_inventory.txt");
const EXTENSION_INVENTORY_SOURCE: &str = include_str!("fixtures/runtime_libc_extensions.txt");

#[derive(Debug, Default)]
struct ExpectedInventory {
    functions: BTreeMap<String, FunctionProvider>,
    statics: BTreeMap<String, String>,
    types: BTreeSet<String>,
    root_constants: BTreeSet<String>,
    associated_constants: BTreeMap<String, (usize, u64)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FunctionProvider {
    family: String,
    symbol: String,
}

#[derive(Debug, Default)]
struct CanonicalSurface {
    functions: BTreeSet<String>,
    provider_function_names: BTreeSet<String>,
    statics: BTreeSet<String>,
    types: BTreeSet<String>,
    root_constants: BTreeSet<String>,
    associated_constants: BTreeMap<String, BTreeSet<String>>,
}

fn expected_inventory() -> ExpectedInventory {
    expected_inventory_from_sources(&[
        ("libc_bindings_inventory.txt", INVENTORY_SOURCE),
        ("runtime_libc_extensions.txt", EXTENSION_INVENTORY_SOURCE),
    ])
}

fn expected_inventory_from_sources(sources: &[(&str, &str)]) -> ExpectedInventory {
    let mut inventory = ExpectedInventory::default();

    for &(source_name, source) in sources {
        let mut section = "";
        for (index, raw_line) in source.lines().enumerate() {
            let line = raw_line.split('#').next().unwrap().trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                section = line;
                continue;
            }

            match section {
                "[functions.system-libc]"
                | "[functions.system-libm]"
                | "[functions.system-libresolv]"
                | "[functions.local-compat]" => {
                    let (name, symbol) = line.split_once('=').unwrap_or((line, line));
                    let previous = inventory.functions.insert(
                        name.to_string(),
                        FunctionProvider {
                            family: section.to_string(),
                            symbol: symbol.to_string(),
                        },
                    );
                    assert!(previous.is_none(), "duplicate inventory function {name}");
                }
                "[statics.system-libc]" | "[statics.local-compat]" => {
                    let previous = inventory
                        .statics
                        .insert(line.to_string(), section.to_string());
                    assert!(previous.is_none(), "duplicate inventory static {line}");
                }
                "[types]" => {
                    assert!(
                        inventory.types.insert(line.to_string()),
                        "duplicate inventory type {line}"
                    );
                }
                "[root-constants]" => {
                    assert!(
                        inventory.root_constants.insert(line.to_string()),
                        "duplicate inventory root constant {line}"
                    );
                }
                "[associated-constants]" => {
                    let mut fields = line.split_whitespace();
                    let parent = fields.next().expect("missing associated-constant parent");
                    let count = fields
                        .next()
                        .expect("missing associated-constant count")
                        .parse()
                        .expect("invalid associated-constant count");
                    let fingerprint = u64::from_str_radix(
                        fields
                            .next()
                            .expect("missing associated-constant fingerprint"),
                        16,
                    )
                    .expect("invalid associated-constant fingerprint");
                    assert!(
                        fields.next().is_none(),
                        "extra associated-constant inventory field"
                    );
                    assert!(
                        inventory
                            .associated_constants
                            .insert(parent.to_string(), (count, fingerprint))
                            .is_none(),
                        "duplicate associated-constant parent {parent}"
                    );
                }
                _ => panic!(
                    "unknown inventory section in {source_name} at line {}: {section}",
                    index + 1
                ),
            }
        }
    }

    inventory
}

fn rust_sources(directory: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    for entry in fs::read_dir(directory).expect("failed to read Rust source directory") {
        let path = entry.expect("failed to read Rust source entry").path();
        if path.is_dir() {
            sources.extend(rust_sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push(path);
        }
    }
    sources.sort();
    sources
}

// The fixed C2Rust output has regular item formatting. These helpers only
// balance foreign/impl braces and inspect item-leading tokens; they intentionally
// are not a general Rust parser. Root items rely on the generator's zero-indent
// shape so braces in function bodies, comments and strings are irrelevant.
fn foreign_blocks(source: &str) -> Vec<&str> {
    braced_blocks(source, "unsafe extern \"C\" {")
        .into_iter()
        .map(|(_, block)| block)
        .collect()
}

fn braced_blocks<'a>(source: &'a str, marker: &str) -> Vec<(String, &'a str)> {
    let mut blocks = Vec::new();
    let mut remaining = source;

    while let Some(marker_offset) = remaining.find(marker) {
        let header = remaining[..marker_offset]
            .lines()
            .next_back()
            .unwrap_or("")
            .trim()
            .to_string();
        let block_start = marker_offset + marker.len();
        let block_source = &remaining[block_start..];
        let mut depth = 1usize;
        let mut block_end = None;

        for (offset, character) in block_source.char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        block_end = Some(offset);
                        break;
                    }
                }
                _ => {}
            }
        }

        let block_end = block_end.unwrap_or_else(|| panic!("unterminated block after {marker}"));
        blocks.push((header, &block_source[..block_end]));
        remaining = &block_source[block_end + 1..];
    }

    blocks
}

fn impl_blocks(source: &str) -> Vec<(String, &str)> {
    let mut blocks = Vec::new();
    let mut remaining = source;

    while let Some(marker_offset) = remaining.find("impl ") {
        let line_start = remaining[..marker_offset]
            .rfind('\n')
            .map_or(0, |offset| offset + 1);
        if !remaining[line_start..marker_offset].trim().is_empty() {
            remaining = &remaining[marker_offset + "impl ".len()..];
            continue;
        }

        let declaration = &remaining[marker_offset + "impl ".len()..];
        let Some(parent) = identifier_after(declaration, "") else {
            remaining = declaration;
            continue;
        };
        let opening = declaration
            .find('{')
            .expect("impl block is missing an opening brace");
        if declaration[..opening].contains(" for ") {
            remaining = &declaration[opening + 1..];
            continue;
        }

        let block_source = &declaration[opening + 1..];
        let mut depth = 1usize;
        let mut block_end = None;
        for (offset, character) in block_source.char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        block_end = Some(offset);
                        break;
                    }
                }
                _ => {}
            }
        }
        let block_end = block_end.expect("unterminated impl block");
        blocks.push((parent.to_string(), &block_source[..block_end]));
        remaining = &block_source[block_end + 1..];
    }

    blocks
}

fn identifier_after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let tail = line.split_once(marker)?.1.trim_start();
    let length = tail
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        .count();
    (length != 0).then(|| &tail[..length])
}

fn foreign_function_names(source: &str) -> BTreeSet<String> {
    foreign_blocks(source)
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| identifier_after(line, "fn "))
        .map(str::to_string)
        .collect()
}

fn foreign_static_names(source: &str) -> BTreeSet<String> {
    foreign_blocks(source)
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| {
            let tail = line.split_once("static ")?.1.trim_start();
            identifier_after(tail.strip_prefix("mut ").unwrap_or(tail), "")
        })
        .map(str::to_string)
        .collect()
}

fn public_type_names(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            ["pub type ", "pub struct ", "pub union "]
                .into_iter()
                .find_map(|marker| {
                    line.strip_prefix(marker)
                        .and_then(|tail| identifier_after(tail, ""))
                })
        })
        .map(str::to_string)
        .collect()
}

fn root_constant_names(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| {
            line.strip_prefix("pub const ")
                .and_then(|tail| identifier_after(tail, ""))
        })
        .map(str::to_string)
        .collect()
}

fn associated_constant_names(source: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut constants = BTreeMap::new();
    for (parent, block) in impl_blocks(source) {
        let names = block
            .lines()
            .filter_map(|line| {
                line.trim_start()
                    .strip_prefix("pub const ")
                    .and_then(|tail| identifier_after(tail, ""))
            })
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        if !names.is_empty() {
            constants
                .entry(parent)
                .or_insert_with(BTreeSet::new)
                .extend(names);
        }
    }
    constants
}

fn fnv1a_names(names: &BTreeSet<String>) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in names
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
        .bytes()
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn canonical_surface(source: &str) -> CanonicalSurface {
    let functions = foreign_function_names(source);
    CanonicalSurface {
        provider_function_names: functions.clone(),
        functions,
        statics: foreign_static_names(source),
        types: public_type_names(source),
        root_constants: root_constant_names(source),
        associated_constants: associated_constant_names(source),
    }
}

fn libc_type_aliases(source: &str, canonical_types: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut aliases = BTreeMap::new();
    for statement in source.split(';') {
        let Some((_, tail)) = statement.rsplit_once("crate::platform::libc_bindings::") else {
            continue;
        };
        let tail = tail.trim();
        let entries = if let Some(group) = tail.strip_prefix('{') {
            group
                .strip_suffix('}')
                .unwrap_or(group)
                .split(',')
                .collect()
        } else {
            vec![tail]
        };

        for entry in entries {
            let mut fields = entry.split_whitespace();
            let Some(canonical) = fields.next() else {
                continue;
            };
            if !canonical_types.contains(canonical) {
                continue;
            }
            let local = match (fields.next(), fields.next()) {
                (Some("as"), Some(alias)) => alias,
                _ => canonical,
            };
            aliases.insert(local.to_string(), canonical.to_string());
        }
    }
    aliases
}

fn source_violations(source: &str, surface: &CanonicalSurface) -> Vec<String> {
    let mut violations = Vec::new();

    for name in foreign_function_names(source).intersection(&surface.provider_function_names) {
        violations.push(format!("foreign function {name}"));
    }
    for name in foreign_static_names(source).intersection(&surface.statics) {
        violations.push(format!("foreign static {name}"));
    }

    let aliases = libc_type_aliases(source, &surface.types);
    for name in public_type_names(source) {
        if surface.types.contains(&name) || aliases.contains_key(&name) {
            violations.push(format!("public type {name}"));
        }
    }
    for name in root_constant_names(source).intersection(&surface.root_constants) {
        violations.push(format!("root constant {name}"));
    }
    for (local_parent, names) in associated_constant_names(source) {
        let canonical_parent = aliases
            .get(&local_parent)
            .map(String::as_str)
            .unwrap_or(&local_parent);
        let Some(canonical_names) = surface.associated_constants.get(canonical_parent) else {
            continue;
        };
        for name in names.intersection(canonical_names) {
            violations.push(format!("associated constant {local_parent}::{name}"));
        }
    }

    violations.sort();
    violations
}

fn has_direct_libc_dependency(manifest: &str) -> bool {
    let mut dependency_section = false;
    for raw_line in manifest.lines() {
        let line = raw_line.split('#').next().unwrap().trim();
        if line.starts_with('[') && line.ends_with(']') {
            let section = &line[1..line.len() - 1];
            if section.ends_with("dependencies.libc") {
                return true;
            }
            dependency_section =
                section.ends_with("dependencies") || section.contains("dependencies.");
            continue;
        }
        if !dependency_section || !line.contains('=') {
            continue;
        }
        let (key, value) = line.split_once('=').unwrap();
        let key = key.trim().trim_matches(['\'', '"']);
        if key == "libc"
            || key.starts_with("libc.")
            || (key == "package"
                && matches!(
                    value.trim().trim_end_matches(',').trim(),
                    "\"libc\"" | "'libc'"
                ))
            || (value.contains("package")
                && (value.contains("\"libc\"") || value.contains("'libc'")))
        {
            return true;
        }
    }
    false
}

const APPROVED_NIX_LIBC_EXECVE: &str = "nix::libc::execve";

fn contains_direct_libc_reference(source: &str, allow_nix_execve: bool) -> bool {
    let source = if allow_nix_execve {
        source.replacen(APPROVED_NIX_LIBC_EXECVE, "", 1)
    } else {
        source.to_owned()
    };
    ["::libc::", "use ::libc", "extern crate libc", "libc::"]
        .into_iter()
        .any(|forbidden| source.contains(forbidden))
}

#[test]
fn expected_inventory_matches_the_complete_canonical_surface() {
    let inventory = expected_inventory();
    let canonical = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/libc_bindings.rs"),
    )
    .expect("failed to read libc_bindings.rs");
    let surface = canonical_surface(&canonical);

    assert_eq!(inventory.functions.len(), 196);
    assert_eq!(
        inventory
            .functions
            .values()
            .filter(|provider| provider.family == "[functions.system-libc]")
            .count(),
        178
    );
    assert_eq!(
        inventory
            .functions
            .values()
            .filter(|provider| provider.family == "[functions.system-libm]")
            .count(),
        3
    );
    assert_eq!(
        inventory
            .functions
            .values()
            .filter(|provider| provider.family == "[functions.system-libresolv]")
            .count(),
        2
    );
    assert_eq!(
        inventory
            .functions
            .values()
            .filter(|provider| provider.family == "[functions.local-compat]")
            .count(),
        13
    );
    assert_eq!(
        inventory.functions.keys().cloned().collect::<BTreeSet<_>>(),
        surface.functions,
        "canonical libc-family function inventory changed"
    );

    assert_eq!(inventory.statics.len(), 6);
    assert_eq!(
        inventory
            .statics
            .values()
            .filter(|family| family.as_str() == "[statics.system-libc]")
            .count(),
        4
    );
    assert_eq!(
        inventory.statics.keys().cloned().collect::<BTreeSet<_>>(),
        surface.statics,
        "canonical libc-family static inventory changed"
    );
    assert_eq!(
        inventory.types, surface.types,
        "canonical public type inventory changed"
    );
    assert_eq!(
        inventory.root_constants, surface.root_constants,
        "canonical root constant inventory changed"
    );
    assert_eq!(
        inventory.associated_constants.len(),
        surface.associated_constants.len(),
        "canonical associated-constant parent inventory changed"
    );
    for (parent, names) in &surface.associated_constants {
        let &(expected_count, expected_fingerprint) = inventory
            .associated_constants
            .get(parent)
            .unwrap_or_else(|| panic!("unclassified associated-constant parent {parent}"));
        assert_eq!(
            names.len(),
            expected_count,
            "associated constants missing from {parent}"
        );
        assert_eq!(
            fnv1a_names(names),
            expected_fingerprint,
            "associated constant names changed for {parent}"
        );
    }
}

#[test]
fn runtime_extension_inventory_is_exact_and_provider_classified() {
    let inventory = expected_inventory_from_sources(&[(
        "runtime_libc_extensions.txt",
        EXTENSION_INVENTORY_SOURCE,
    )]);
    let expected_functions = ["fstat", "gnu_dev_major", "gnu_dev_minor", "posix_memalign"]
        .into_iter()
        .map(|name| {
            (
                name.to_string(),
                FunctionProvider {
                    family: "[functions.system-libc]".to_string(),
                    symbol: name.to_string(),
                },
            )
        })
        .collect();

    assert_eq!(inventory.functions, expected_functions);
    assert_eq!(
        inventory
            .root_constants
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["POLLNVAL", "POLLOUT", "S_IFCHR", "S_IFREG"]
    );
    assert!(inventory.statics.is_empty());
    assert!(inventory.types.is_empty());
    assert!(inventory.associated_constants.is_empty());
}

#[test]
fn libc_family_items_are_only_declared_by_the_canonical_module() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest.join("src");
    let canonical_path = source_root.join("platform/libc_bindings.rs");
    let canonical = fs::read_to_string(&canonical_path).expect("failed to read libc_bindings.rs");
    let inventory = expected_inventory();
    let mut surface = canonical_surface(&canonical);
    surface.provider_function_names = inventory
        .functions
        .values()
        .map(|provider| provider.symbol.clone())
        .chain(inventory.functions.keys().cloned())
        .collect();

    for path in rust_sources(&source_root) {
        if path == canonical_path {
            continue;
        }
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        let violations = source_violations(&source, &surface);
        assert!(
            violations.is_empty(),
            "{} independently declares libc-family items: {}",
            path.display(),
            violations.join(", ")
        );
    }
}

#[test]
fn cargo_and_rust_sources_do_not_reference_the_third_party_libc_crate_directly() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo_toml =
        fs::read_to_string(manifest.join("Cargo.toml")).expect("failed to read Cargo.toml");
    assert!(
        !has_direct_libc_dependency(&cargo_toml),
        "Cargo.toml contains a direct libc dependency"
    );

    for path in rust_sources(&manifest.join("src")) {
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        let allow_nix_execve = path.ends_with("process/exec.rs");
        if allow_nix_execve {
            assert_eq!(
                source.matches(APPROVED_NIX_LIBC_EXECVE).count(),
                1,
                "{} must contain exactly one approved nix libc execve boundary",
                path.display()
            );
        }
        assert!(
            !contains_direct_libc_reference(&source, allow_nix_execve),
            "{} contains a forbidden direct third-party libc reference",
            path.display()
        );
    }
}

#[test]
fn lexical_audit_rejects_crafted_noncanonical_items() {
    let surface = CanonicalSurface {
        provider_function_names: ["malloc", "sigaction"].map(str::to_string).into(),
        statics: ["BSDoptarg"].map(str::to_string).into(),
        types: ["CTypeMask", "FILE", "bitstr_t", "termios_input_speed"]
            .map(str::to_string)
            .into(),
        root_constants: ["EINVAL"].map(str::to_string).into(),
        associated_constants: [(
            "CTypeMask".to_string(),
            ["_ISalpha"].map(str::to_string).into(),
        )]
        .into(),
        ..CanonicalSurface::default()
    };

    let illegal = r#"
unsafe extern "C" {
    unsafe fn malloc(_: usize) -> *mut core::ffi::c_void;
    unsafe fn sigaction();
    static mut BSDoptarg: *mut core::ffi::c_char;
}
pub struct FILE { private: u8 }
pub type bitstr_t = core::ffi::c_uchar;
pub const EINVAL: core::ffi::c_int = 22;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
impl C2Rust_Unnamed { pub const _ISalpha: Self = Self(1); }
pub use crate::platform::libc_bindings::termios_input_speed as C2Rust_Unnamed_3;
pub union C2Rust_Unnamed_3 { pub __ispeed: u32, pub c_ispeed: u32 }
"#;
    assert_eq!(
        source_violations(illegal, &surface),
        [
            "associated constant C2Rust_Unnamed::_ISalpha",
            "foreign function malloc",
            "foreign function sigaction",
            "foreign static BSDoptarg",
            "public type C2Rust_Unnamed_3",
            "public type FILE",
            "public type bitstr_t",
            "root constant EINVAL",
        ]
    );
}

#[test]
fn lexical_audit_allows_reexports_compat_definitions_and_nonlibc_items() {
    let surface = CanonicalSurface {
        provider_function_names: ["BSDgetopt", "malloc"].map(str::to_string).into(),
        statics: ["BSDoptarg"].map(str::to_string).into(),
        types: ["CTypeMask", "FILE"].map(str::to_string).into(),
        root_constants: ["EINVAL"].map(str::to_string).into(),
        associated_constants: [(
            "CTypeMask".to_string(),
            ["_ISalpha"].map(str::to_string).into(),
        )]
        .into(),
        ..CanonicalSurface::default()
    };

    let legitimate = r#"
use crate::platform::libc_bindings::{malloc, FILE, EINVAL};
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
#[unsafe(no_mangle)]
pub static mut BSDoptarg: *mut core::ffi::c_char = core::ptr::null_mut();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn BSDgetopt(_: i32) -> i32 { 0 }
unsafe extern "C" { unsafe fn event_add(); static mut tmux_object: i32; }
pub struct FILE_handle;
pub const EINVAL_FOR_EVENT: i32 = 22;
impl NonLibcObject { pub const _ISalpha: Self = Self; }
"#;
    assert!(source_violations(legitimate, &surface).is_empty());
}

#[test]
fn cargo_dependency_audit_catches_direct_and_renamed_libc_dependencies() {
    assert!(has_direct_libc_dependency(
        "[dependencies]\nlibc = \"0.2\"\n"
    ));
    assert!(has_direct_libc_dependency(
        "[target.'cfg(unix)'.dependencies]\nsystem = { package = \"libc\", version = \"0.2\" }\n"
    ));
    assert!(has_direct_libc_dependency(
        "[dependencies.libc]\nversion = \"0.2\"\n"
    ));
    assert!(has_direct_libc_dependency(
        "[dependencies.system]\npackage = \"libc\"\nversion = \"0.2\"\n"
    ));
    assert!(has_direct_libc_dependency(
        "[dependencies]\nsystem = {\npackage = 'libc',\nversion = '0.2'\n}\n"
    ));
    assert!(has_direct_libc_dependency(
        "[target.'cfg(unix)'.build-dependencies.libc]\nversion = '0.2'\n"
    ));
    assert!(!has_direct_libc_dependency(
        "[dependencies]\nc2rust-bitfields = \"0.22\"\n"
    ));
    assert!(contains_direct_libc_reference("use ::libc::malloc;", false));
    assert!(contains_direct_libc_reference(
        "libc::free(pointer);",
        false
    ));
    assert!(!contains_direct_libc_reference(
        "use crate::platform::libc_bindings::{malloc, free};",
        false
    ));
    assert!(!contains_direct_libc_reference(
        "unsafe { nix::libc::execve(path, argv, envp) };",
        true
    ));
    assert!(contains_direct_libc_reference(
        "unsafe { nix::libc::execve(path, argv, envp); nix::libc::free(ptr) };",
        true
    ));
}
