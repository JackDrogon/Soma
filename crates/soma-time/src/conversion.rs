//! Calendar conversion functions preserving the fixed libc time boundary.
use jiff::tz::TimeZone;
use soma_text::c_string::c_string_bytes;

use super::calendar::Calendar;
use super::time_locale::TimeLocale;

/// Mirrors `localtime_r()`: resolves TZ or system zoneinfo and captures local fields.
/// An unrepresentable timestamp produces a calendar with absent fields, not a formatting error.
///
/// ```
/// assert!(soma_time::conversion::localtime(0).is_convertible());
/// ```
pub fn localtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::system(), false)
}

/// Mirrors `gmtime_r()`: captures UTC fields with GMT rather than TZ's UTC abbreviation.
/// An unrepresentable timestamp produces a calendar with absent fields.
///
/// ```
/// use soma_time::conversion::gmtime;
/// use soma_time::time_locale::TimeLocale;
/// assert_eq!(gmtime(0).format_clock(b"%F %T", TimeLocale::POSIX), b"1970-01-01 00:00:00");
/// ```
pub fn gmtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::UTC, true)
}

/// Replaces `ctime_r()` with owned English, locale-independent bytes and a trailing LF.
/// Uses the system timezone; an unconvertible timestamp yields empty bytes.
///
/// ```
/// let bytes = soma_time::conversion::ctime(0);
/// assert_eq!(bytes.len(), 25);
/// assert!(bytes.ends_with(b"\n"));
/// ```
pub fn ctime(timestamp: i64) -> Vec<u8> {
    let calendar = localtime(timestamp);
    // ctime_r guarantees only 26 bytes, unlike strftime; never expose a truncated year or prefix.
    let mut output = [0u8; 26];
    if calendar.format_into(b"%a %b %e %T %Y\n", TimeLocale::POSIX, &mut output) == 0 {
        return Vec::new();
    }
    c_string_bytes(&output).to_vec()
}

#[cfg(test)]
mod tests {
    use soma_test_harness::child_test::ChildTest;

    use super::ctime;

    #[test]
    fn ctime_rejects_years_that_do_not_fit_its_fixed_buffer() {
        use std::env;
        let Ok(zone) = env::var("SOMA_CTIME_ZONE") else {
            for zone in ["UTC", "America/New_York", "Asia/Shanghai"] {
                let output =
                    ChildTest::new("conversion::tests::ctime_rejects_years_that_do_not_fit_its_fixed_buffer")
                        .env("TZ", zone)
                        .env("SOMA_CTIME_ZONE", zone)
                        .output();
                assert!(
                    output
                        .status
                        .success(),
                    "{zone}: {output:?}"
                );
            }
            return;
        };
        let expected = match zone.as_str() {
            "UTC" => [
                "",
                "Thu Jan  1 00:00:00 -999\n",
                "Sat Jan  1 00:00:00 0\n",
                "Fri Jan  1 00:00:00 9999\n",
                "Fri Dec 31 23:59:59 9999\n",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
            ],
            "America/New_York" => [
                "",
                "",
                "Fri Dec 31 19:03:58 -1\n",
                "Thu Dec 31 19:00:00 9998\n",
                "Fri Dec 31 18:59:59 9999\n",
                "Fri Dec 31 19:00:00 9999\n",
                "",
                "",
                "",
                "",
                "",
                "",
            ],
            "Asia/Shanghai" => [
                "",
                "Thu Jan  1 08:05:43 -999\n",
                "Sat Jan  1 08:05:43 0\n",
                "Fri Jan  1 08:00:00 9999\n",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
            ],
            _ => panic!("unexpected timezone: {zone}"),
        };
        for (timestamp, expected) in [
            -93724128000,
            -93692592000,
            -62167219200,
            253370764800,
            253402300799,
            253402300800,
            253402318800,
            3093527980800,
            67768036191676799,
            -67768040609723038,
            i64::MIN,
            i64::MAX,
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(ctime(timestamp), expected.as_bytes(), "{zone}: timestamp={timestamp}");
        }
    }
}
