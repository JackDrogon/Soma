#![allow(unsafe_code)]

use crate::platform::bytes::c_string_bytes;
use crate::platform::libc_bindings::{ctime_r, gmtime_r, localtime_r, strftime as c_strftime, tm};
use std::ffi::CStr;
use std::mem;

/// Keeps libc's timezone pointer private so formatting cannot receive a fabricated calendar.
#[derive(Clone, Copy)]
pub(crate) struct Calendar(tm);

impl Calendar {
    pub(crate) fn year(&self) -> i32 {
        self.0
            .tm_year
    }

    pub(crate) fn month(&self) -> i32 {
        self.0
            .tm_mon
    }

    pub(crate) fn hour(&self) -> i32 {
        self.0
            .tm_hour
    }

    pub(crate) fn second(&self) -> i32 {
        self.0
            .tm_sec
    }
}

/// Uses the process C locale and timezone, retaining the zero-calendar fallback on conversion failure.
pub(crate) fn localtime(timestamp: i64) -> Calendar {
    // SAFETY: zero is valid for tm; libc writes only this local value and supplies its timezone pointer.
    unsafe {
        let mut calendar: tm = mem::zeroed();
        localtime_r(&timestamp, &mut calendar);
        Calendar(calendar)
    }
}

/// UTC conversion preserves libc's leap-second semantics for clock-mode's second comparison.
pub(crate) fn gmtime(timestamp: i64) -> Calendar {
    // SAFETY: zero is valid for tm and gmtime_r receives live input and output values.
    unsafe {
        let mut calendar: tm = mem::zeroed();
        gmtime_r(&timestamp, &mut calendar);
        Calendar(calendar)
    }
}

/// Writes locale bytes within the caller's original bound; zero retains strftime's failure/empty result.
pub(crate) fn strftime_into(format: &CStr, calendar: &Calendar, output: &mut [u8]) -> usize {
    // SAFETY: the format is terminated, the calendar comes from libc, and the writable bound is exact.
    unsafe {
        c_strftime(
            output
                .as_mut_ptr()
                .cast(),
            output.len(),
            format.as_ptr(),
            &calendar.0,
        )
    }
}

/// Owns a clock display's locale bytes with the same 64-byte limit as the C clock-mode buffer.
pub(crate) fn strftime(format: &CStr, calendar: &Calendar) -> Vec<u8> {
    let mut buffer = [0u8; 64];
    strftime_into(format, calendar, &mut buffer);
    let mut output = Vec::with_capacity(buffer.len());
    output.extend_from_slice(c_string_bytes(&buffer));
    output
}

/// ctime is an English, locale-independent representation with a trailing LF.
pub(crate) fn ctime(timestamp: i64) -> Vec<u8> {
    let mut output = [0u8; 512];
    // SAFETY: ctime_r receives a live timestamp and a buffer larger than its fixed terminated result.
    unsafe {
        ctime_r(
            &timestamp,
            output
                .as_mut_ptr()
                .cast(),
        )
    };
    c_string_bytes(&output).to_vec()
}
