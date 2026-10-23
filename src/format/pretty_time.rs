use super::time::LocalTime;
use super::value::copied_value;
use crate::platform::TimeLocale;
use bstr::BString;

/// A timestamp displayed using tmux's age-dependent local date format.
/// Owns Unix seconds and a recent-time seconds-display policy; formatting samples the current clock.
pub struct PrettyTime {
    timestamp: i64,
    seconds: bool,
}

impl PrettyTime {
    /// Retains a timestamp and whether recent dates include seconds, without formatting or reading the clock.
    pub fn new(timestamp: i64, seconds: bool) -> Self {
        Self {
            timestamp,
            seconds,
        }
    }

    /// Formats owned locale bytes, including seconds only for dates less than a day old.
    /// Port of `format_pretty_time()`; future timestamps use their own clock as the age baseline.
    pub fn format(&self, locale: TimeLocale) -> BString {
        let mut buffer = [0u8; 9];
        let now = jiff::Timestamp::now()
            .as_second()
            .max(self.timestamp);
        let current = LocalTime::new(now, locale);
        let calendar = LocalTime::new(self.timestamp, locale);
        if !current
            .calendar()
            .is_convertible()
            || !calendar
                .calendar()
                .is_convertible()
        {
            return BString::default();
        }
        let age = now - self.timestamp;
        let format = if age < 86400 {
            if self.seconds { "%H:%M:%S" } else { "%H:%M" }
        } else if calendar
            .calendar()
            .year()
            == current
                .calendar()
                .year()
            && calendar
                .calendar()
                .month()
                == current
                    .calendar()
                    .month()
            || age < 28 * 86400
        {
            "%a%d"
        } else if calendar
            .calendar()
            .year()
            == current
                .calendar()
                .year()
            && calendar
                .calendar()
                .month()
                < current
                    .calendar()
                    .month()
            || calendar
                .calendar()
                .year()
                == current
                    .calendar()
                    .year()
                    - 1
                && calendar
                    .calendar()
                    .month()
                    > current
                        .calendar()
                        .month()
        {
            "%d%b"
        } else {
            "%h%y"
        };
        calendar.write(&mut buffer, format.as_bytes());
        copied_value(&buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::{PrettyTime, TimeLocale};
    use crate::format::test_support::timezone_test;

    /// Given a future timestamp, when displayed, then its own clock is used with optional seconds.
    #[test]
    fn future_dates_use_their_clock_without_an_age_label() {
        let Some(zone) = timezone_test(
            "format::pretty_time::tests::future_dates_use_their_clock_without_an_age_label",
            &["UTC", "America/New_York"],
        ) else {
            return;
        };
        let clock = if zone == "UTC" { "00:00:00" } else { "19:00:00" };
        for seconds in [false, true] {
            let expected = if seconds { clock } else { &clock[..5] };
            let actual = PrettyTime::new(4102444800, seconds).format(TimeLocale::POSIX);
            assert_eq!(actual.as_slice(), expected.as_bytes(), "{zone}: seconds={seconds}");
        }
    }

    /// Given a timestamp from 1970, when displayed, then the locale's abbreviated month and year survive.
    #[test]
    fn old_dates_keep_the_locale_month_and_year_bytes() {
        if timezone_test(
            "format::pretty_time::tests::old_dates_keep_the_locale_month_and_year_bytes",
            &["UTC", "America/New_York"],
        )
        .is_none()
        {
            return;
        }
        let timestamp = 86400i64;
        // When
        let core = crate::app::core::test_support::test_core();
        let actual = PrettyTime::new(timestamp, true).format(
            *core
                .format_borrow()
                .time_locale(),
        );
        // Then
        assert_eq!(actual.as_slice(), b"Jan70");
    }

    #[test]
    fn extended_dates_use_local_clocks_and_reject_failed_conversion() {
        let Some(zone) = timezone_test(
            "format::pretty_time::tests::extended_dates_use_local_clocks_and_reject_failed_conversion",
            &["UTC", "America/New_York", "Asia/Shanghai"],
        ) else {
            return;
        };
        let (clocks, dates) = match zone.as_str() {
            "UTC" => (["00:00:00", "00:00:00", "00:00:00", "23:59:59"], ["Jan00", "Jan52"]),
            "America/New_York" => (["19:00:00", "19:00:00", "19:00:00", "18:59:59"], ["Dec99", "Jan52"]),
            "Asia/Shanghai" => (["08:00:00", "08:00:00", "08:00:00", ""], ["Jan00", "Jan52"]),
            _ => panic!("unexpected timezone: {zone}"),
        };
        for (timestamp, clock) in [253370764800, 253402300800, 3093527980800, 67768036191676799]
            .into_iter()
            .zip(clocks)
        {
            for seconds in [false, true] {
                let expected = if seconds || clock.is_empty() {
                    clock
                } else {
                    &clock[..5]
                };
                assert_eq!(
                    PrettyTime::new(timestamp, seconds)
                        .format(TimeLocale::POSIX)
                        .as_slice(),
                    expected.as_bytes(),
                    "{zone}: timestamp={timestamp}, seconds={seconds}"
                );
            }
        }
        for (timestamp, expected) in [-3217862419200, -67768040609647201]
            .into_iter()
            .zip(dates)
        {
            assert_eq!(
                PrettyTime::new(timestamp, false)
                    .format(TimeLocale::POSIX)
                    .as_slice(),
                expected.as_bytes(),
                "{zone}: timestamp={timestamp}"
            );
        }
        for timestamp in [i64::MIN, i64::MAX] {
            assert!(
                PrettyTime::new(timestamp, true)
                    .format(TimeLocale::POSIX)
                    .is_empty()
            );
        }
    }
}
