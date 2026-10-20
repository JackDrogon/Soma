use super::value::composed_value;
use crate::platform::time as platform_time;
use crate::platform::{Calendar, TimeLocale};
use bstr::BString;
use std::ffi::CStr;

/// A local calendar kept behind the byte-oriented formatting boundary.
/// Owns a converted calendar and locale snapshot; does not retain a borrowed formatting buffer.
#[derive(Clone, Copy)]
pub(super) struct LocalTime(Calendar, TimeLocale);

impl LocalTime {
    /// Returns the converted calendar without changing the retained locale.
    pub(crate) fn calendar(&self) -> Calendar {
        self.0
    }

    /// Converts Unix seconds using the platform's local timezone and retains the requested locale.
    pub(super) fn new(timestamp: i64, locale: TimeLocale) -> Self {
        Self(platform_time::localtime(timestamp), locale)
    }

    /// Writes locale-aware strftime bytes into the caller's NUL-terminated destination.
    /// Returns the byte count excluding NUL, or zero for an unavailable calendar, empty format or
    /// insufficient buffer. Failure may leave an already-written prefix in the destination.
    pub(super) fn write(&self, output: &mut [u8], format: &CStr) -> usize {
        self.0
            .format_into(format.to_bytes(), self.1, output)
    }
}

/// ctime is locale-independent, unlike strftime; keep its distinct English layout.
pub(super) fn clock_string(timestamp: i64) -> BString {
    let mut output = platform_time::ctime(timestamp);
    if output.last() == Some(&b'\n') {
        output.pop();
    }
    BString::from(output)
}

/// Port of `format_relative_time()`: formats elapsed Unix seconds using at most two leading units.
/// Equal timestamps yield `0s`; a future timestamp returns `None` without reading the clock.
pub(super) fn relative_time(t: i64, now: i64) -> Option<BString> {
    if t > now {
        return None;
    }
    if t == now {
        return Some(BString::from(b"0s"));
    }
    let age = now - t;
    let days = (age / 86400) as u32;
    let hours = (age % 86400 / 3600) as u32;
    let minutes = (age % 3600 / 60) as u32;
    let seconds = (age % 60) as u32;
    let text = if days != 0 {
        if hours != 0 {
            composed_value(|message| write!(message, "{days}d{hours}h"))
        } else {
            composed_value(|message| write!(message, "{days}d"))
        }
    } else if hours != 0 {
        if minutes != 0 {
            composed_value(|message| write!(message, "{hours}h{minutes}m"))
        } else {
            composed_value(|message| write!(message, "{hours}h"))
        }
    } else if minutes != 0 {
        if seconds != 0 {
            composed_value(|message| write!(message, "{minutes}m{seconds}s"))
        } else {
            composed_value(|message| write!(message, "{minutes}m"))
        }
    } else {
        composed_value(|message| write!(message, "{seconds}s"))
    };
    Some(text)
}

/// Formats the signed difference in Unix seconds; future timestamps produce negative values.
/// Port of `format_time_difference()` with an explicit current-time snapshot.
pub(super) fn time_difference(t: i64, now: i64) -> BString {
    composed_value(|message| write!(message, "{}", now - t))
}

#[cfg(test)]
mod tests {
    use super::{BString, clock_string, relative_time};
    use super::{LocalTime, TimeLocale};
    use std::ffi::CString;

    /// Given signed timestamps, when converted and formatted, then libc preserves seconds and raw bytes.
    #[test]
    fn signed_timestamps_and_non_utf8_formats_survive() {
        // Given
        for timestamp in [-2208988800, -1, 0, 951782400, 2147483648] {
            let calendar = LocalTime::new(timestamp, TimeLocale::POSIX);
            let mut output = [0u8; 64];
            let format = CString::new(b"%s-%%-\xff".as_slice()).unwrap();
            // When
            let length = calendar.write(&mut output, &format);
            // Then
            let mut expected = timestamp
                .to_string()
                .into_bytes();
            expected.extend_from_slice(b"-%-\xff");
            assert_eq!(&output[..length], expected, "timestamp={timestamp}");
        }
    }

    /// Given an empty or undersized destination, when formatting, then strftime reports zero.
    #[test]
    fn empty_formats_and_exact_buffer_bounds_are_preserved() {
        // Given
        let calendar = LocalTime::new(0, TimeLocale::POSIX);
        let mut output = [0u8; 5];
        // When / Then
        assert_eq!(calendar.write(&mut [], c"x"), 0);
        assert_eq!(calendar.write(&mut output, c""), 0);
        assert_eq!(calendar.write(&mut output, c"12345"), 0);
        assert_eq!(calendar.write(&mut output, c"1234"), 4);
        assert_eq!(&output, b"1234\0");
    }

    mod calendar_bytes {
        use super::clock_string;

        /// Given a pre-epoch or leap-day timestamp, when ctime is displayed, then its English bytes lose only LF.
        #[test]
        fn ctime_keeps_its_fixed_english_layout_without_a_newline() {
            let Some(zone) = crate::format::test_support::timezone_test(
                "format::time::tests::calendar_bytes::ctime_keeps_its_fixed_english_layout_without_a_newline",
                &["UTC", "America/New_York"],
            ) else {
                return;
            };
            let expected = if zone == "UTC" {
                ["Wed Dec 31 23:59:59 1969", "Thu Jan  1 00:00:00 1970", "Tue Feb 29 00:00:00 2000"]
            } else {
                ["Wed Dec 31 18:59:59 1969", "Wed Dec 31 19:00:00 1969", "Mon Feb 28 19:00:00 2000"]
            };
            for (timestamp, expected) in [-1, 0, 951782400]
                .into_iter()
                .zip(expected)
            {
                assert_eq!(
                    clock_string(timestamp).as_slice(),
                    expected.as_bytes(),
                    "{zone}: timestamp={timestamp}"
                );
            }
        }
    }

    mod relative {
        use super::{BString, relative_time};

        /// Given elapsed times at unit boundaries, when formatted, then only the two leading units are kept.
        #[test]
        fn unit_boundaries_and_future_absence_are_preserved() {
            // Given
            let now = 200000;
            for (age, expected) in [
                (0, "0s"),
                (59, "59s"),
                (60, "1m"),
                (61, "1m1s"),
                (3600, "1h"),
                (3661, "1h1m"),
                (86400, "1d"),
                (90061, "1d1h"),
            ] {
                // When / Then
                assert_eq!(relative_time(now - age, now), Some(BString::from(expected)), "age={age}");
            }
            assert_eq!(relative_time(now + 1, now), None);
        }
    }
}
