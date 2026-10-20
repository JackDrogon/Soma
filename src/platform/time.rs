//! Calendar conversion functions preserving the fixed libc time boundary.
use super::bytes::c_string_bytes;
use super::{Calendar, TimeLocale};
use jiff::tz::TimeZone;

/// Mirrors `localtime_r()`: resolves TZ or system zoneinfo and captures local fields.
/// An unrepresentable timestamp produces a calendar with absent fields, not a formatting error.
pub fn localtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::system(), false)
}

/// Mirrors `gmtime_r()`: captures UTC fields with GMT rather than TZ's UTC abbreviation.
/// An unrepresentable timestamp produces a calendar with absent fields.
pub fn gmtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::UTC, true)
}

/// Replaces `ctime_r()` with owned English, locale-independent bytes and a trailing LF.
/// Uses the system timezone; an unconvertible timestamp yields empty bytes.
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
    use super::ctime;
    use std::process::Command;

    #[test]
    fn ctime_rejects_years_that_do_not_fit_its_fixed_buffer() {
        let Ok(zone) = std::env::var("SOMA_CTIME_ZONE") else {
            for zone in ["UTC", "America/New_York", "Asia/Shanghai"] {
                let output = Command::new("/usr/bin/timeout")
                    .arg("10")
                    .arg(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "platform::time::tests::ctime_rejects_years_that_do_not_fit_its_fixed_buffer",
                    ])
                    .env("TZ", zone)
                    .env("SOMA_CTIME_ZONE", zone)
                    .output()
                    .unwrap();
                assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"));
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
