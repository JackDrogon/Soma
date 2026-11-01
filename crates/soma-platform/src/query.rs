#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]

use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;
use std::ptr;

use bstr::BString;
use nix::libc;
use soma_text::c_string::c_string_bytes;

/// Selects which raw passwd string is copied before the NSS scratch buffer is reused.
#[derive(Clone, Copy)]
pub(super) enum UserField {
    Name,
    Home,
    Shell,
}

/// Borrowed NSS query by numeric identity or raw byte name, with the requested user field.
/// It owns neither the query name nor the libc result storage.
#[derive(Clone, Copy)]
pub(super) enum Query<'a> {
    UserId(u32, UserField),
    UserName(&'a [u8], UserField),
    GroupId(u32),
    GroupName(&'a [u8]),
}

/// One NSS attempt: an owned field, an absent/failed query, or ERANGE requiring larger storage.
pub(super) enum Lookup {
    Found(u32, BString),
    Missing,
    BufferTooSmall,
}

impl Query<'_> {
    /// Keeps the uninitialized storage, C result pointers and copying inside one syscall boundary.
    pub(super) fn read(self, buffer: &mut [MaybeUninit<u8>]) -> Lookup {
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
                    libc::getpwuid_r(uid, user.as_mut_ptr(), storage, buffer.len(), &mut user_result)
                }
                Self::UserName(name, _) => {
                    let name = terminated_name(name);
                    libc::getpwnam_r(name.as_ptr(), user.as_mut_ptr(), storage, buffer.len(), &mut user_result)
                }
                Self::GroupId(gid) => {
                    libc::getgrgid_r(gid, group.as_mut_ptr(), storage, buffer.len(), &mut group_result)
                }
                Self::GroupName(name) => {
                    let name = terminated_name(name);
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

/// Keep both named NSS calls on the same first-NUL boundary.
fn terminated_name(name: &[u8]) -> CString {
    CString::new(c_string_bytes(name)).expect("the name was cut at its first NUL")
}
