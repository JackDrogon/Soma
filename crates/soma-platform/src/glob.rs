//! Byte-preserving filesystem globbing for source-file paths.
//! Replaces `glob(pattern, 0, ...)` in tmux's `cmd-source-file.c`; matching uses the local fnmatch engine.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;

use bstr::BString;
use rustix::io;
use soma_error::error::{ConfigError, Result};
use soma_text::fnmatch;

/// Expands path segments with glob flags=0 semantics, but orders the resulting paths by bytes.
/// `path` is the original source-file argument, before quoting or joining the cwd.
/// Empty patterns or expansions return `ConfigFilePatternUnmatched` with ENOENT and the original path.
pub fn glob_matches(pattern: &[u8], path: &[u8]) -> Result<Vec<BString>> {
    if pattern.is_empty() {
        return Err(ConfigError::ConfigFilePatternUnmatched {
            path: BString::from(path),
            source: io::Errno::NOENT.into(),
        }
        .into());
    }
    let mut paths = vec![BString::default()];
    let mut last_segment_is_pattern = false;

    for (index, segment) in pattern
        .split(|byte| *byte == b'/')
        .enumerate()
    {
        if let Some(literal) = literal_glob_segment(segment) {
            for path in &mut paths {
                append_path_segment(path, &literal, index != 0);
            }
            if !segment.is_empty() {
                last_segment_is_pattern = false;
            }
        } else {
            paths = expand_glob_segment(&paths, segment, index != 0);
            last_segment_is_pattern = true;
        }
        if paths.is_empty() {
            return Err(ConfigError::ConfigFilePatternUnmatched {
                path: BString::from(path),
                source: io::Errno::NOENT.into(),
            }
            .into());
        }
    }

    let trailing_slash = pattern.last() == Some(&b'/');
    if trailing_slash || !last_segment_is_pattern {
        paths.retain_mut(|path| {
            if trailing_slash && last_segment_is_pattern {
                return fs::metadata(OsStr::from_bytes(path)).is_ok_and(|metadata| metadata.is_dir());
            }
            // glibc strips trailing slashes from literal files, but keeps them on directories.
            let end = path
                .iter()
                .rposition(|byte| *byte != b'/')
                .map_or(usize::from(path.starts_with(b"/")), |index| index + 1);
            let literal = OsStr::from_bytes(&path[..end]);
            let exists = fs::symlink_metadata(literal).is_ok();
            if trailing_slash && !fs::metadata(literal).is_ok_and(|metadata| metadata.is_dir()) {
                path.truncate(end);
            }
            exists
        });
    }
    if paths.is_empty() {
        return Err(ConfigError::ConfigFilePatternUnmatched {
            path: BString::from(path),
            source: io::Errno::NOENT.into(),
        }
        .into());
    }
    paths.sort_unstable();
    Ok(paths)
}

/// Distinguishes active patterns from literals while removing only glob's backslash quoting.
fn literal_glob_segment(segment: &[u8]) -> Option<BString> {
    let mut literal = BString::default();
    literal.reserve(segment.len());
    let mut bracket = false;
    let mut bytes = segment
        .iter()
        .copied();
    while let Some(byte) = bytes.next() {
        match byte {
            b'*' | b'?' => return None,
            b'[' => bracket = true,
            b']' if bracket => return None,
            b'\\' => {
                if let Some(escaped) = bytes.next() {
                    literal.push(escaped);
                }
                continue;
            }
            _ => {}
        }
        literal.push(byte);
    }
    Some(literal)
}

/// Preserve a separator even for an empty segment: glob retains repeated slashes.
fn append_path_segment(path: &mut BString, segment: &[u8], separated: bool) {
    path.reserve(segment.len() + usize::from(separated));
    if separated {
        path.push(b'/');
    }
    path.extend_from_slice(segment);
}

/// Directory errors are ignored, as glob without GLOB_ERR does; fnmatch only sees individual names.
fn expand_glob_segment(prefixes: &[BString], segment: &[u8], separated: bool) -> Vec<BString> {
    let explicit_dot = segment.starts_with(b".") || segment.starts_with(b"\\.");
    let mut paths = Vec::new();
    for prefix in prefixes {
        let directory = if prefix.is_empty() {
            b".".as_slice()
        } else {
            prefix.as_slice()
        };
        let Ok(entries) = fs::read_dir(OsStr::from_bytes(directory)) else {
            continue;
        };
        let names = entries.filter_map(|entry| {
            entry
                .ok()
                .map(|entry| entry.file_name())
        });
        // read_dir omits these two names, but an explicit-dot glob may match them.
        let dot_names = [OsString::from("."), OsString::from("..")];
        for name in dot_names
            .into_iter()
            .chain(names)
        {
            let name = name.as_bytes();
            if (name.starts_with(b".") && !explicit_dot) || !fnmatch::matches(segment, name, false) {
                continue;
            }
            let mut path = BString::default();
            path.reserve(prefix.len() + name.len() + usize::from(separated));
            path.extend_from_slice(prefix);
            append_path_segment(&mut path, name, separated);
            paths.push(path);
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use bstr::BString;
    use soma_error::error::Result;

    use super::glob_matches;

    mod glob_paths {
        use std::ffi::OsStr;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::path::PathBuf;
        use std::{fs, process};

        use soma_test_harness::child_test;

        use super::{BString, OsStrExt, Result, glob_matches};

        /// Given literal and wildcard segments, when appended, then empty segments preserve repeated slashes.
        #[test]
        fn repeated_slashes_survive_segment_expansion() {
            // Given
            let files = Files::new("separators", &[b"raw-\xff/file.conf"]);
            // When / Then
            files.expect_paths(b"raw-\xff//file.conf", &[b"raw-\xff//file.conf"]);
            files.expect_paths(b"raw-*//*.conf", &[b"raw-\xff//file.conf"]);
        }

        /// A private filesystem tree whose names and patterns retain their original bytes.
        struct Files(PathBuf);

        impl Files {
            fn new(case: &str, names: &[&[u8]]) -> Self {
                let root = child_test::repo_root()
                    .join("_ref/tmp")
                    .join(format!("glob-{case}-{}", process::id()));
                fs::create_dir_all(&root).expect("create glob fixture");
                for name in names {
                    let path = root.join(OsStr::from_bytes(name));
                    fs::create_dir_all(
                        path.parent()
                            .unwrap(),
                    )
                    .expect("create nested directory");
                    fs::write(path, b"").expect("create glob file");
                }
                Self(root)
            }

            fn path(&self, name: &[u8]) -> BString {
                BString::from(
                    self.0
                        .join(OsStr::from_bytes(name))
                        .as_os_str()
                        .as_bytes(),
                )
            }

            fn expand(&self, pattern: &[u8]) -> Result<Vec<BString>> {
                glob_matches(&self.path(pattern), pattern)
            }

            fn expect_paths(&self, pattern: &[u8], names: &[&[u8]]) {
                let actual = self
                    .expand(pattern)
                    .unwrap_or_else(|_| panic!("no matches for {pattern:?}"));
                let expected: Vec<_> = names
                    .iter()
                    .map(|name| self.path(name))
                    .collect();
                assert_eq!(actual, expected, "pattern {pattern:?}");
            }
        }

        impl Drop for Files {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).expect("remove glob fixture");
            }
        }

        /// Given visible and hidden files, when globbed, then only an explicit leading dot matches hidden names.
        #[test]
        fn hidden_files_need_an_explicit_dot() {
            // Given
            let files = Files::new("hidden", &[b"a.conf", b".hidden.conf"]);
            // When / Then
            files.expect_paths(b"*.conf", &[b"a.conf"]);
            files.expect_paths(b".*.conf", &[b".hidden.conf"]);
            files.expect_paths(b"\\.hidden.conf", &[b".hidden.conf"]);
            files.expect_paths(b".*", &[b".", b"..", b".hidden.conf"]);
            assert!(
                files
                    .expand(b"[.]hidden.conf")
                    .is_err()
            );
        }

        /// Given nested directories, a hidden directory and a file, when expanded, then traversal stays by segment.
        #[test]
        fn nested_segments_follow_directories_and_sort_complete_paths() {
            // Given
            let files =
                Files::new("nested", &[b"z/inner/b.conf", b"a/inner/a.conf", b".hidden/inner/c.conf", b"file"]);
            symlink(
                "a",
                files
                    .0
                    .join("link"),
            )
            .expect("directory symlink");
            // When / Then
            files.expect_paths(b"*/inner/*.conf", &[b"a/inner/a.conf", b"link/inner/a.conf", b"z/inner/b.conf"]);
            files.expect_paths(b".*/inner/*.conf", &[b".hidden/inner/c.conf"]);
            assert!(
                files
                    .expand(b"file/*.conf")
                    .is_err()
            );
        }

        /// Given literal metacharacters and incomplete brackets, when quoted or unmatched, then names stay literal.
        #[test]
        fn escaped_metacharacters_and_unclosed_brackets_stay_literal() {
            // Given
            let files = Files::new(
                "escaped",
                &[
                    b"literal*.conf",
                    b"what?.conf",
                    b"[ab].conf",
                    b"[open.conf",
                    b"slash\\.conf",
                    b"*.dir/a.conf",
                ],
            );
            // When / Then
            for (pattern, name) in [
                (b"literal\\*.conf".as_slice(), b"literal*.conf".as_slice()),
                (b"what\\?.conf", b"what?.conf"),
                (b"\\[ab].conf", b"[ab].conf"),
                (b"[open.conf", b"[open.conf"),
                (b"slash\\\\.conf", b"slash\\.conf"),
                (b"\\*.dir/*.conf", b"*.dir/a.conf"),
            ] {
                files.expect_paths(pattern, &[name]);
            }
        }

        /// Given raw path bytes, when expanded, then both literal and wildcard directory segments keep those bytes.
        #[test]
        fn non_utf8_names_are_preserved_and_sorted_by_bytes() {
            // Given
            let files = Files::new("bytes", &[b"raw-\xff/z.conf", b"raw-\xff/a.conf", b"raw-\xfe/b.conf"]);
            // When / Then
            files.expect_paths(b"raw-*/*.conf", &[b"raw-\xfe/b.conf", b"raw-\xff/a.conf", b"raw-\xff/z.conf"]);
            files.expect_paths(b"raw-\xff/*.conf", &[b"raw-\xff/a.conf", b"raw-\xff/z.conf"]);
        }

        /// Given many matching directories, when result buffers grow, then every path remains in byte order.
        #[test]
        fn repeated_growth_keeps_all_matching_paths_in_byte_order() {
            // Given
            let names: Vec<_> = (0..96)
                .map(|index| format!("dir-{index:03}/raw-\u{ff}.conf").into_bytes())
                .collect();
            let name_views: Vec<_> = names
                .iter()
                .map(Vec::as_slice)
                .collect();
            let files = Files::new("growth", &name_views);
            // When / Then
            files.expect_paths(b"dir-*/*.conf", &name_views);
            assert!(glob_matches(b"", b"").is_err());
        }

        /// Given literal files, dangling links and directories, when globbed, then libc's slash handling is retained.
        #[test]
        fn literal_paths_and_trailing_slashes_keep_glibc_semantics() {
            // Given
            let files = Files::new("literal", &[b"dir/a.conf"]);
            symlink(
                "missing",
                files
                    .0
                    .join("dangling"),
            )
            .expect("dangling symlink");
            // When / Then
            files.expect_paths(b"dangling", &[b"dangling"]);
            files.expect_paths(b"d*", &[b"dangling", b"dir"]);
            files.expect_paths(b"d*/", &[b"dir/"]);
            files.expect_paths(b"dir/", &[b"dir/"]);
            files.expect_paths(b"dir/a.conf/", &[b"dir/a.conf"]);
            assert!(
                files
                    .expand(b"missing")
                    .is_err()
            );
            assert!(
                files
                    .expand(b"missing*")
                    .is_err()
            );
        }

        /// Given names with shell expansion syntax, when globbed, then neither braces nor tilde are expanded.
        #[test]
        fn braces_and_tilde_are_literal() {
            // Given
            let files = Files::new("shell", &[b"{a,b}.conf", b"~.conf", b"a.conf"]);
            // When / Then
            files.expect_paths(b"{a,b}.conf", &[b"{a,b}.conf"]);
            files.expect_paths(b"~.conf", &[b"~.conf"]);
            assert!(
                files
                    .expand(b"{a,z}.conf")
                    .is_err()
            );
        }

        /// Given readable and unreadable directories, when expanded without GLOB_ERR, then failures are skipped.
        #[test]
        fn unreadable_directories_are_skipped() {
            use std::fs;
            use std::io::ErrorKind;
            // Given
            let files = Files::new("permissions", &[b"blocked/a.conf", b"readable/b.conf"]);
            let blocked = files
                .0
                .join("blocked");
            let permissions = fs::metadata(&blocked)
                .unwrap()
                .permissions();
            fs::set_permissions(&blocked, fs::Permissions::from_mode(0o0)).unwrap();
            // When
            let denied = fs::read_dir(&blocked)
                .err()
                .map(|error| error.kind());
            let actual = files.expand(b"*/*.conf");
            let no_match = files.expand(b"blocked/*.conf");
            fs::set_permissions(&blocked, permissions).unwrap();
            // Then
            assert_eq!(denied, Some(ErrorKind::PermissionDenied), "fixture must deny directory reads");
            assert_eq!(actual.ok(), Some(vec![files.path(b"readable/b.conf")]));
            assert!(no_match.is_err());
        }
    }
}
