use super::*;
use crate::platform::time::{self as platform_time, Calendar, TimeLocale};

/// A local calendar kept behind the byte-oriented formatting boundary.
#[derive(Clone, Copy)]
pub(super) struct LocalTime(Calendar, TimeLocale);

impl LocalTime {
    pub(super) fn new(timestamp: i64, locale: TimeLocale) -> Self {
        Self(platform_time::localtime(timestamp), locale)
    }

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

/// A timestamp displayed using tmux's age-dependent local date format.
pub struct PrettyTime {
    timestamp: i64,
    seconds: bool,
}

impl PrettyTime {
    pub fn new(timestamp: i64, seconds: bool) -> Self {
        Self {
            timestamp,
            seconds,
        }
    }

    /// Formats owned locale bytes, including seconds only for dates less than a day old.
    pub(crate) fn format(&self, locale: TimeLocale) -> BString {
        let mut buffer = [0u8; 9];
        let now = jiff::Timestamp::now()
            .as_second()
            .max(self.timestamp);
        let age = now - self.timestamp;
        let current = LocalTime::new(now, locale);
        let calendar = LocalTime::new(self.timestamp, locale);
        let format = if age < 86400 {
            if self.seconds { c"%H:%M:%S" } else { c"%H:%M" }
        } else if calendar
            .0
            .year()
            == current
                .0
                .year()
            && calendar
                .0
                .month()
                == current
                    .0
                    .month()
            || age < 28 * 86400
        {
            c"%a%d"
        } else if calendar
            .0
            .year()
            == current
                .0
                .year()
            && calendar
                .0
                .month()
                < current
                    .0
                    .month()
            || calendar
                .0
                .year()
                == current
                    .0
                    .year()
                    - 1
                && calendar
                    .0
                    .month()
                    > current
                        .0
                        .month()
        {
            c"%d%b"
        } else {
            c"%h%y"
        };
        calendar.write(&mut buffer, format);
        copied_value(&buffer)
    }
}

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

pub(super) fn time_difference(t: i64, now: i64) -> BString {
    composed_value(|message| write!(message, "{}", now - t))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod calendar_bytes {
        use super::*;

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

        /// Given a pre-epoch or leap-day timestamp, when ctime is displayed, then its English bytes lose only LF.
        #[test]
        fn ctime_keeps_its_fixed_english_layout_without_a_newline() {
            // Given
            for timestamp in [-1, 0, 951782400] {
                let mut command = std::process::Command::new("/usr/bin/timeout");
                command
                    .args(["2", "/bin/date", "--date"])
                    .arg(format!("@{timestamp}"))
                    .arg("+%a %b %e %H:%M:%S %Y");
                command.env("LC_ALL", "C");
                let output = command
                    .output()
                    .expect("date oracle starts");
                assert!(
                    output
                        .status
                        .success(),
                    "date oracle failed: {output:?}"
                );
                // When / Then
                assert_eq!(
                    clock_string(timestamp).as_slice(),
                    output
                        .stdout
                        .strip_suffix(b"\n")
                        .unwrap()
                );
            }
        }
    }

    mod pretty {
        use super::*;

        /// GNU date supplies an independent locale-byte oracle without raw libc access in tests.
        fn date_bytes(timestamp: i64, format: &str) -> BString {
            let output = std::process::Command::new("/usr/bin/timeout")
                .args(["2", "/bin/date", "--date"])
                .arg(format!("@{timestamp}"))
                .arg(format!("+{format}"))
                .env("LC_ALL", "C")
                .output()
                .expect("date oracle starts");
            assert!(
                output
                    .status
                    .success(),
                "date oracle failed: {output:?}"
            );
            BString::from(
                output
                    .stdout
                    .strip_suffix(b"\n")
                    .expect("date ends with LF"),
            )
        }

        /// Given a future timestamp, when displayed, then its own clock is used with optional seconds.
        #[test]
        fn future_dates_use_their_clock_without_an_age_label() {
            // Given
            let timestamp = jiff::Timestamp::now().as_second() + 86400;
            for (seconds, format) in [(false, "%H:%M"), (true, "%H:%M:%S")] {
                let expected = date_bytes(timestamp, format);

                // When
                let actual = Some(PrettyTime::new(timestamp, seconds).format(TimeLocale::POSIX));

                // Then
                assert_eq!(actual, Some(expected), "seconds={seconds}");
            }
        }

        /// Given a timestamp from 1970, when displayed, then the locale's abbreviated month and year survive.
        #[test]
        fn old_dates_keep_the_locale_month_and_year_bytes() {
            // Given
            let timestamp = 86400i64;
            let expected = date_bytes(timestamp, "%h%y");

            // When
            let core = crate::app::core::test_support::test_core();
            let actual = Some(PrettyTime::new(timestamp, true).format(core.time_locale()));

            // Then
            assert_eq!(actual, Some(expected));
        }
    }

    mod relative {
        use super::*;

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
