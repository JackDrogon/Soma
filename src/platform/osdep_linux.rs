use crate::error::ConfigError;
use crate::geometry::Size;
use crate::platform::fnmatch;
use bstr::BString;
use rustix::termios::{Winsize, tcgetpgrp, tcgetsid, tcsetwinsize};
use std::ffi::{OsStr, OsString};
use std::os::fd::BorrowedFd;
use std::os::unix::ffi::OsStrExt;
use std::{fs, io};

// Keep the fixed Linux baseline's path-byte limit when reading process directories.
const PATH_MAX: usize = 4096;

fn process_cwd(pid: i32) -> Option<BString> {
    let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let bytes = path
        .as_os_str()
        .as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let length = bytes
        .len()
        .min(PATH_MAX);
    Some(BString::from(&bytes[..length]))
}

/// Returns the foreground process's argv[0] bytes; Linux does not need the tty name.
pub(crate) fn osdep_get_name(fd: Option<BorrowedFd<'_>>, _tty: &[u8]) -> Option<BString> {
    let pgrp = tcgetpgrp(fd?)
        .ok()?
        .as_raw_pid();
    let mut name = std::fs::read(format!("/proc/{pgrp}/cmdline")).ok()?;
    if let Some(end) = name
        .iter()
        .position(|byte| *byte == 0)
    {
        name.truncate(end);
    }
    if name.is_empty() {
        return None;
    }
    Some(BString::from(name))
}

/// Returns the foreground process group's current directory as owned bytes.
pub(crate) fn osdep_get_cwd(fd: Option<BorrowedFd<'_>>) -> Option<BString> {
    let fd = fd?;
    let pgrp = tcgetpgrp(fd)
        .ok()?
        .as_raw_pid();
    if let Some(cwd) = process_cwd(pgrp) {
        return Some(cwd);
    }
    let sid = tcgetsid(fd)
        .ok()?
        .as_raw_pid();
    process_cwd(sid)
}

/// Applies the kernel's 16-bit size representation, including tmux's truncated pixel products.
pub(crate) fn set_terminal_size(fd: BorrowedFd<'_>, size: Size, pixels: Size) -> io::Result<()> {
    let columns = size.width as u16;
    let rows = size.height as u16;
    let size = Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: (u64::from(pixels.width) * u64::from(columns)) as u16,
        ws_ypixel: (u64::from(pixels.height) * u64::from(rows)) as u16,
    };
    tcsetwinsize(fd, size).map_err(io::Error::from)
}

/// Failed FIONREAD and EOF both mean no pending bytes, as in pane destruction's original predicate.
pub(crate) fn has_pending_data(fd: BorrowedFd<'_>) -> bool {
    rustix::io::ioctl_fionread(fd).is_ok_and(|bytes| bytes > 0)
}

/// Expands path segments with glob flags=0 semantics, but orders the resulting paths by bytes.
/// `path` is the original source-file argument, before quoting or joining the cwd.
pub(crate) fn glob_matches(pattern: &[u8], path: &[u8]) -> crate::error::Result<Vec<BString>> {
    if pattern.is_empty() {
        return Err(ConfigError::ConfigFilePatternUnmatched {
            path: BString::from(path),
            source: rustix::io::Errno::NOENT.into(),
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
                source: rustix::io::Errno::NOENT.into(),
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
            source: rustix::io::Errno::NOENT.into(),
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
    use super::*;
    use crate::platform::pty::open_pty;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixStream;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    mod glob_paths {
        use super::*;
        use std::ffi::OsStr;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::path::{Path, PathBuf};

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
                let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("_ref/tmp")
                    .join(format!("glob-{case}-{}", std::process::id()));
                std::fs::create_dir_all(&root).expect("create glob fixture");
                for name in names {
                    let path = root.join(OsStr::from_bytes(name));
                    std::fs::create_dir_all(
                        path.parent()
                            .unwrap(),
                    )
                    .expect("create nested directory");
                    std::fs::write(path, b"").expect("create glob file");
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

            fn expand(&self, pattern: &[u8]) -> crate::error::Result<Vec<BString>> {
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
                std::fs::remove_dir_all(&self.0).expect("remove glob fixture");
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
            // Given
            let files = Files::new("permissions", &[b"blocked/a.conf", b"readable/b.conf"]);
            let blocked = files
                .0
                .join("blocked");
            let permissions = std::fs::metadata(&blocked)
                .unwrap()
                .permissions();
            std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o0)).unwrap();
            // When
            let denied = std::fs::read_dir(&blocked)
                .err()
                .map(|error| error.kind());
            let actual = files.expand(b"*/*.conf");
            let no_match = files.expand(b"blocked/*.conf");
            std::fs::set_permissions(&blocked, permissions).unwrap();
            // Then
            assert_eq!(denied, Some(std::io::ErrorKind::PermissionDenied), "fixture must deny directory reads");
            assert_eq!(actual.ok(), Some(vec![files.path(b"readable/b.conf")]));
            assert!(no_match.is_err());
        }
    }

    mod foreground_process {
        use super::*;

        /// A real controlling PTY with a foreground cat process and a byte-preserving argv[0].
        struct Foreground {
            master: OwnedFd,
            child: Child,
        }

        impl Foreground {
            fn cat(name: &[u8]) -> Self {
                let pty = open_pty(None, None).expect("foreground PTY");
                let child = Command::new("/usr/bin/setsid")
                    .args(["--ctty", "/bin/bash", "-c", "exec -a \"$1\" /bin/cat -u", "bash"])
                    .arg(std::ffi::OsStr::from_bytes(name))
                    .current_dir("/")
                    .stdin(Stdio::from(
                        pty.slave
                            .try_clone()
                            .expect("child stdin"),
                    ))
                    .stdout(Stdio::from(
                        pty.slave
                            .try_clone()
                            .expect("child stdout"),
                    ))
                    .stderr(Stdio::from(pty.slave))
                    .spawn()
                    .expect("foreground child");
                let foreground = Self {
                    master: pty.master,
                    child,
                };
                // The process name changes during exec before the new argv is available to /proc readers.
                let path = format!(
                    "/proc/{}/cmdline",
                    foreground
                        .child
                        .id()
                );
                let expected = [name, b"\0-u\0"].concat();
                let deadline = Instant::now() + Duration::from_secs(5);
                while std::fs::read(&path)
                    .ok()
                    .as_deref()
                    != Some(expected.as_slice())
                {
                    assert!(Instant::now() < deadline, "foreground child did not exec cat");
                    std::thread::yield_now();
                }
                foreground
            }
        }

        impl Drop for Foreground {
            fn drop(&mut self) {
                let _ = self
                    .child
                    .kill();
                let _ = self
                    .child
                    .wait();
            }
        }

        /// Given non-UTF-8 argv[0] and later arguments, when probed, then only argv[0] is returned unchanged.
        #[test]
        fn name_stops_at_nul_and_preserves_bytes() {
            // Given
            let foreground = Foreground::cat(b"foreground-\xff");
            // When
            let name = osdep_get_name(
                Some(
                    foreground
                        .master
                        .as_fd(),
                ),
                b"unused tty",
            );
            // Then
            assert_eq!(name, Some(BString::from(b"foreground-\xff")));
        }

        /// Given an empty argv[0], when probed, then later command-line arguments do not become the name.
        #[test]
        fn empty_name_returns_none() {
            // Given
            let foreground = Foreground::cat(b"");
            // When / Then
            assert_eq!(
                osdep_get_name(
                    Some(
                        foreground
                            .master
                            .as_fd()
                    ),
                    b""
                ),
                None
            );
        }

        /// Given a foreground process in /, when its cwd is probed, then the process group's cwd is returned.
        #[test]
        fn cwd_comes_from_foreground_process() {
            // Given
            let foreground = Foreground::cat(b"foreground cwd");
            // When / Then
            assert_eq!(
                osdep_get_cwd(Some(
                    foreground
                        .master
                        .as_fd()
                )),
                Some(BString::from("/"))
            );
        }

        /// Given no descriptor or a non-terminal, when probed, then both probes return None.
        #[test]
        fn absent_and_non_terminal_descriptors_have_no_process() {
            // Given
            let file = File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            for fd in [None, Some(file.as_fd())] {
                assert_eq!(osdep_get_name(fd, b""), None);
                assert_eq!(osdep_get_cwd(fd), None);
            }
        }
    }

    mod terminal_dimensions {
        use super::*;

        /// Given cell and pixel sizes, when set, then zero and 16-bit truncation match the kernel representation.
        #[test]
        fn size_and_pixel_products_keep_their_16_bit_representation() {
            // Given
            let pty = open_pty(None, None).expect("sizing PTY");
            let cases = [
                (
                    Size {
                        width: 120,
                        height: 40,
                    },
                    Size {
                        width: 9,
                        height: 18,
                    },
                    (120, 40, 1080, 720),
                ),
                (
                    Size::default(),
                    Size {
                        width: 9,
                        height: 18,
                    },
                    (0, 0, 0, 0),
                ),
                (
                    Size {
                        width: 65537,
                        height: 65538,
                    },
                    Size {
                        width: 65537,
                        height: 32769,
                    },
                    (1, 2, 1, 2),
                ),
            ];
            for (size, pixels, expected) in cases {
                // When
                set_terminal_size(
                    pty.master
                        .as_fd(),
                    size,
                    pixels,
                )
                .expect("set PTY size");
                let actual = rustix::termios::tcgetwinsize(
                    pty.slave
                        .as_fd(),
                )
                .expect("read PTY size");
                // Then
                assert_eq!(
                    (actual.ws_col, actual.ws_row, actual.ws_xpixel, actual.ws_ypixel),
                    expected,
                    "size={size:?}, pixels={pixels:?}"
                );
            }
        }

        /// Given a non-terminal descriptor, when resized, then ENOTTY is propagated.
        #[test]
        fn non_terminal_resize_keeps_the_os_error() {
            // Given
            let file = File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            let error = set_terminal_size(file.as_fd(), Size::default(), Size::default()).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(rustix::io::Errno::NOTTY.raw_os_error()));
        }
    }

    mod pending_data {
        use super::*;

        /// Given a real stream, when bytes arrive, drain and reach EOF, then only unread bytes count as pending.
        #[test]
        fn unread_bytes_are_pending_but_empty_and_eof_are_not() {
            // Given
            let (mut reader, mut writer) = UnixStream::pair().expect("pending data stream");
            assert!(!has_pending_data(reader.as_fd()));
            // When
            writer
                .write_all(b"pending-\xff")
                .expect("write stream");
            // Then
            assert!(has_pending_data(reader.as_fd()));
            let mut bytes = [0; 9];
            reader
                .read_exact(&mut bytes)
                .expect("drain stream");
            assert_eq!(&bytes, b"pending-\xff");
            assert!(!has_pending_data(reader.as_fd()));
            drop(writer);
            assert!(!has_pending_data(reader.as_fd()));
        }

        /// Given an unsupported descriptor, when FIONREAD fails, then no data is reported.
        #[test]
        fn failed_probe_returns_false() {
            // Given
            let file = File::open("/dev/null").expect("unsupported descriptor");
            // When / Then
            assert!(!has_pending_data(file.as_fd()));
        }
    }
}
