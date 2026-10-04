#![allow(unsafe_code)]

//! Byte-preserving NSS lookups. Errors and missing entries both retain the old `None` policy.

use crate::platform::bytes::build_c_string;
use bstr::BString;
use nix::libc;
use rustix::process::{Gid, Uid};
use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::ptr;

/// Reads a user's raw name without borrowing libc's shared account storage.
pub(crate) fn user_name(uid: Uid) -> Option<BString> {
    AccountBuffer::default()
        .lookup(Query::UserId(uid, UserField::Name))
        .map(|(_, value)| value)
}

/// Reads a user's home directory, without applying the caller's HOME override.
pub(crate) fn user_home(uid: Uid) -> Option<BString> {
    AccountBuffer::default()
        .lookup(Query::UserId(uid, UserField::Home))
        .map(|(_, value)| value)
}

/// Reads the account's shell; executable-path validation remains with the caller.
pub(crate) fn user_shell(uid: Uid) -> Option<BString> {
    AccountBuffer::default()
        .lookup(Query::UserId(uid, UserField::Shell))
        .map(|(_, value)| value)
}

/// Resolves a byte name to the UID and canonical account name, ending at the first NUL.
pub(crate) fn user_by_name(name: &[u8]) -> Option<(Uid, BString)> {
    let name = build_c_string(|output| output.bytes(name));
    AccountBuffer::default()
        .lookup(Query::UserName(&name, UserField::Name))
        .map(|(id, name)| (Uid::from_raw(id), name))
}

/// Resolves a byte name to its home directory, ending at the first NUL.
pub(crate) fn user_home_by_name(name: &[u8]) -> Option<BString> {
    let name = build_c_string(|output| output.bytes(name));
    AccountBuffer::default()
        .lookup(Query::UserName(&name, UserField::Home))
        .map(|(_, value)| value)
}

/// Reads a group's raw name without borrowing libc's shared account storage.
pub(crate) fn group_name(gid: Gid) -> Option<BString> {
    AccountBuffer::default()
        .lookup(Query::GroupId(gid))
        .map(|(_, value)| value)
}

/// Resolves a byte name to the GID and canonical group name, ending at the first NUL.
pub(crate) fn group_by_name(name: &[u8]) -> Option<(Gid, BString)> {
    let name = build_c_string(|output| output.bytes(name));
    AccountBuffer::default()
        .lookup(Query::GroupName(&name))
        .map(|(id, name)| (Gid::from_raw(id), name))
}

#[derive(Clone, Copy)]
enum UserField {
    Name,
    Home,
    Shell,
}

#[derive(Clone, Copy)]
enum Query<'a> {
    UserId(Uid, UserField),
    UserName(&'a CStr, UserField),
    GroupId(Gid),
    GroupName(&'a CStr),
}

enum Lookup {
    Found(u32, BString),
    Missing,
    BufferTooSmall,
}

#[derive(Default)]
struct AccountBuffer {
    bytes: Vec<u8>,
}

impl AccountBuffer {
    fn lookup(&mut self, query: Query<'_>) -> Option<(u32, BString)> {
        if self
            .bytes
            .capacity()
            == 0
        {
            self.bytes
                .reserve(1024);
        }
        loop {
            match query.read(
                self.bytes
                    .spare_capacity_mut(),
            ) {
                Lookup::Found(id, value) => return Some((id, value)),
                Lookup::Missing => return None,
                Lookup::BufferTooSmall => {
                    // NSS records have no fixed size limit; only ERANGE permits retrying this query.
                    let capacity = self
                        .bytes
                        .capacity();
                    self.bytes
                        .reserve(capacity + 1);
                }
            }
        }
    }
}

impl Query<'_> {
    /// Keeps the uninitialized storage, C result pointers and copying inside one syscall boundary.
    fn read(self, buffer: &mut [MaybeUninit<u8>]) -> Lookup {
        let mut user = MaybeUninit::<libc::passwd>::uninit();
        let mut group = MaybeUninit::<libc::group>::uninit();
        let mut user_result = ptr::null_mut();
        let mut group_result = ptr::null_mut();
        let storage = buffer
            .as_mut_ptr()
            .cast();
        // SAFETY: libc may write the entire buffer and the selected record. On success its result points
        // to that initialized record and its strings are terminated in buffer; copy before buffer reuse.
        unsafe {
            let status = match self {
                Self::UserId(uid, _) => {
                    libc::getpwuid_r(uid.as_raw(), user.as_mut_ptr(), storage, buffer.len(), &mut user_result)
                }
                Self::UserName(name, _) => {
                    libc::getpwnam_r(name.as_ptr(), user.as_mut_ptr(), storage, buffer.len(), &mut user_result)
                }
                Self::GroupId(gid) => {
                    libc::getgrgid_r(gid.as_raw(), group.as_mut_ptr(), storage, buffer.len(), &mut group_result)
                }
                Self::GroupName(name) => {
                    libc::getgrnam_r(name.as_ptr(), group.as_mut_ptr(), storage, buffer.len(), &mut group_result)
                }
            };
            if status == libc::ERANGE {
                return Lookup::BufferTooSmall;
            }
            if status != 0 {
                return Lookup::Missing;
            }
            let (id, value) = match self {
                Self::UserId(_, field) | Self::UserName(_, field) => {
                    let Some(user) = user_result.as_ref() else {
                        return Lookup::Missing;
                    };
                    let value = match field {
                        UserField::Name => user.pw_name,
                        UserField::Home => user.pw_dir,
                        UserField::Shell => user.pw_shell,
                    };
                    (user.pw_uid, value)
                }
                Self::GroupId(_) | Self::GroupName(_) => {
                    let Some(group) = group_result.as_ref() else {
                        return Lookup::Missing;
                    };
                    (group.gr_gid, group.gr_name)
                }
            };
            if value.is_null() {
                return Lookup::Missing;
            }
            Lookup::Found(id, BString::from(CStr::from_ptr(value).to_bytes()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod reentrant_queries {
        use super::*;

        /// Given the current NSS record, when its fields are queried, then home and shell retain database bytes.
        #[test]
        fn home_and_shell_match_the_password_database() {
            // Given
            let uid = rustix::process::getuid();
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
            let record = output
                .stdout
                .strip_suffix(b"\n")
                .unwrap();
            let fields: Vec<_> = record
                .split(|byte| *byte == b':')
                .collect();
            // When / Then
            assert_eq!(user_home(uid), Some(BString::from(fields[5])));
            assert_eq!(user_shell(uid), Some(BString::from(fields[6])));
        }

        /// Given an undersized real NSS buffer, when retried, then both user and group records remain complete.
        #[test]
        fn erange_grows_the_buffer_and_preserves_names() {
            // Given
            for query in [Query::UserId(Uid::from_raw(0), UserField::Name), Query::GroupId(Gid::from_raw(0))] {
                let mut bytes = [MaybeUninit::uninit(); 1];
                assert!(matches!(query.read(&mut bytes), Lookup::BufferTooSmall));
                let expected = AccountBuffer::default().lookup(query);
                assert!(expected.is_some());
                let mut buffer = AccountBuffer {
                    bytes: Vec::with_capacity(1),
                };
                // When
                let actual = buffer.lookup(query);
                // Then
                assert_eq!(actual, expected);
                assert!(
                    buffer
                        .bytes
                        .capacity()
                        > 1
                );
            }
        }

        /// Given byte account names, when queried, then NUL termination and missing non-UTF-8 names stay intact.
        #[test]
        fn byte_names_round_trip_and_unknown_names_are_absent() {
            // Given
            let uid = rustix::process::getuid();
            let user = user_name(uid).expect("current user exists");
            let group = group_name(Gid::from_raw(0)).expect("root group exists");
            // When / Then
            assert_eq!(user_by_name(&user), Some((uid, user.clone())));
            assert_eq!(user_home_by_name(&user), user_home(uid));
            assert_eq!(group_by_name(&group), Some((Gid::from_raw(0), group.clone())));
            let terminated_user = [user.as_slice(), b"\0\xff"].concat();
            let terminated_group = [group.as_slice(), b"\0\xff"].concat();
            assert_eq!(user_by_name(&terminated_user), Some((uid, user)));
            assert_eq!(group_by_name(&terminated_group), Some((Gid::from_raw(0), group)));
            for name in [b"soma-no-such-account-libc-str".as_slice(), b"\xff", b"", b"raw-\xfe"] {
                assert_eq!(user_by_name(name), None, "{name:?}");
                assert_eq!(user_home_by_name(name), None, "{name:?}");
                assert_eq!(group_by_name(name), None, "{name:?}");
            }
            assert_eq!(user_name(Uid::from_raw_unchecked(u32::MAX)), None);
            assert_eq!(group_name(Gid::from_raw_unchecked(u32::MAX)), None);
            assert_eq!(user_home(Uid::from_raw_unchecked(u32::MAX)), None);
            assert_eq!(user_shell(Uid::from_raw_unchecked(u32::MAX)), None);
        }
    }
}
