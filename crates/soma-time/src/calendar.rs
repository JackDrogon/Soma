//! Locale-aware calendar bytes for tmux's libc time-formatting boundary.
//!
//! Replaces the `strftime` call behind `format_strftime()` and the local/UTC
//! conversions used by clock mode, retaining glibc's padding and partial-write rules.

use jiff::civil::DateTime;
use jiff::fmt::temporal::DateTimePrinter;
use jiff::tz::TimeZone;
use jiff::{Timestamp, civil};
use soma_text::c_string::c_string_bytes;

use super::era::Era;
use super::formatter::Formatter;
use super::lc_time::LcTime;
use super::time_locale::TimeLocale;
use super::time_writer::TimeWriter;

const GREGORIAN_CYCLE_SECONDS: i64 = 146097 * 86400;

/// A copyable snapshot of the `struct tm` fields tmux needs, with original Unix seconds.
/// Missing fields represent an unconvertible timestamp; zone names are resolved when formatting.
///
/// ```
/// use soma_time::calendar::Calendar;
/// use soma_time::conversion::gmtime;
/// let calendar: Calendar = gmtime(0);
/// assert!(calendar.is_convertible());
/// ```
#[derive(Clone, Copy)]
pub struct Calendar {
    fields: Option<CalendarFields>,
    utc: bool,
}

/// A civil date in a representative Gregorian cycle and the original `tm_year` and Unix seconds.
/// The representative zone timestamp preserves offset/abbreviation lookup beyond Jiff's range.
#[derive(Clone, Copy)]
struct CalendarFields {
    datetime: DateTime,
    year: i32,
    timestamp: i64,
    zone_timestamp: Timestamp,
    offset: i32,
}

impl Calendar {
    /// Captures civil fields and offset without retaining the timezone object.
    /// Conversion preserves glibc's signed `tm_year` bounds, including a POSIX rule's UTC prerequisite.
    pub(super) fn from_timestamp(timestamp: i64, zone: TimeZone, utc: bool) -> Self {
        let (civil_timestamp, cycles) = Self::representative_timestamp(timestamp);
        let zone_timestamp = Self::zone_timestamp(timestamp, civil_timestamp, cycles, &zone);
        let fields = zone_timestamp.and_then(|zone_timestamp| {
            let offset = zone.to_offset(zone_timestamp);
            let datetime = offset.to_datetime(civil_timestamp);
            let year = i64::from(datetime.year()) + cycles * 400 - 1900;
            Some(CalendarFields {
                datetime,
                year: i32::try_from(year).ok()?,
                timestamp,
                zone_timestamp,
                offset: offset.seconds(),
            })
        });
        Self {
            fields,
            utc,
        }
    }

    /// Gregorian dates and weekdays repeat exactly, so Jiff can still own all civil arithmetic.
    /// Keep extended representatives one cycle inside its bounds, including ISO-week and offset margins.
    fn representative_timestamp(timestamp: i64) -> (Timestamp, i64) {
        if let Ok(time) = Timestamp::from_second(timestamp) {
            return (time, 0);
        }
        let boundary = if timestamp > 0 {
            Timestamp::MAX.as_second() - GREGORIAN_CYCLE_SECONDS
        } else {
            Timestamp::MIN.as_second() + GREGORIAN_CYCLE_SECONDS
        };
        let cycles = (timestamp - boundary).div_euclid(GREGORIAN_CYCLE_SECONDS);
        let representative = timestamp - cycles * GREGORIAN_CYCLE_SECONDS;
        (Timestamp::from_second(representative).expect("interior Gregorian cycle"), cycles)
    }

    /// Named zones retain their earliest historical offset in the distant past and their final
    /// POSIX rule in the future. glibc overflows the rule's signed-int day count for huge years;
    /// then both changes precede the instant, leaving the offset after the year's last change.
    fn zone_timestamp(
        timestamp: i64,
        civil_timestamp: Timestamp,
        cycles: i64,
        zone: &TimeZone,
    ) -> Option<Timestamp> {
        if cycles == 0 {
            return Some(civil_timestamp);
        }
        let date = TimeZone::UTC
            .to_datetime(civil_timestamp)
            .date();
        // Jiff exposes POSIX zones through serialization, but not a public variant accessor.
        // Unnamed TZif data cannot serialize; named and fixed zones are distinguishable directly.
        let posix = zone
            .iana_name()
            .is_none()
            && zone
                .to_fixed_offset()
                .is_err()
            && DateTimePrinter::new()
                .time_zone_to_string(zone)
                .is_ok();
        if posix {
            // glibc validates UTC fields before applying a standalone POSIX rule's offset.
            i32::try_from(i64::from(date.year()) + cycles * 400 - 1900).ok()?;
        }
        let january_days = timestamp.div_euclid(86400) - i64::from(date.day_of_year()) + 1;
        let past_posix_rules = timestamp < 0 && posix;
        if january_days <= i64::from(i32::MAX) && !past_posix_rules {
            return Some(civil_timestamp);
        }
        let year_end = civil::date(date.year(), 12, 31)
            .at(23, 59, 59, 0)
            .to_zoned(TimeZone::UTC)
            .expect("interior cycle year end")
            .timestamp();
        Some(
            zone.preceding(year_end)
                .next()
                .map_or(civil_timestamp, |transition| transition.timestamp()),
        )
    }

    /// Reports whether conversion succeeded, independently of any later formatting buffer limit.
    ///
    /// ```
    /// assert!(soma_time::conversion::gmtime(0).is_convertible());
    /// assert!(!soma_time::conversion::gmtime(i64::MAX).is_convertible());
    /// ```
    pub fn is_convertible(&self) -> bool {
        self.fields
            .is_some()
    }

    /// Preserves `tm_year`'s years-since-1900 convention, or zero when conversion failed.
    ///
    /// ```
    /// assert_eq!(soma_time::conversion::gmtime(0).year(), 70);
    /// ```
    pub fn year(&self) -> i32 {
        self.fields
            .map_or(0, |fields| fields.year)
    }

    /// Preserves `tm_mon`'s zero-based month convention, or zero when conversion failed.
    ///
    /// ```
    /// assert_eq!(soma_time::conversion::gmtime(0).month(), 0);
    /// ```
    pub fn month(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .month(),
                ) - 1
            })
    }

    /// Exposes the captured 24-hour clock field, or zero when conversion failed.
    ///
    /// ```
    /// assert_eq!(soma_time::conversion::gmtime(3600).hour(), 1);
    /// ```
    pub fn hour(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .hour(),
                )
            })
    }

    /// Exposes the captured seconds field, or zero when conversion failed.
    ///
    /// ```
    /// assert_eq!(soma_time::conversion::gmtime(1).second(), 1);
    /// ```
    pub fn second(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .second(),
                )
            })
    }

    /// Port of `format_strftime()`: writes locale bytes and a terminating NUL within the bound.
    /// The format ends at its first NUL; zone names are resolved against the current system zone.
    /// Returns zero for absent fields, empty output or overflow, preserving any prefix already written.
    ///
    /// ```
    /// use soma_time::conversion::gmtime;
    /// use soma_time::time_locale::TimeLocale;
    /// let mut output = [0; 11];
    /// let length = gmtime(0).format_into(b"%F", TimeLocale::POSIX, &mut output);
    /// assert_eq!(&output[..length], b"1970-01-01");
    /// assert_eq!(output[length], 0);
    /// ```
    pub fn format_into(&self, format: &[u8], locale: TimeLocale, output: &mut [u8]) -> usize {
        let Some(fields) = self.fields else { return 0 };
        let zone = if self.utc { TimeZone::UTC } else { TimeZone::system() };
        let info = zone.to_offset_info(fields.zone_timestamp);
        let lc_time = LcTime::new(locale.into_inner());
        let formatter = Formatter::new(
            fields.datetime,
            fields.year,
            fields.timestamp,
            fields.offset,
            if self.utc { "GMT" } else { info.abbreviation() },
            lc_time,
            Era::for_date(
                i64::from(fields.year) + 1900,
                fields
                    .datetime
                    .date(),
                lc_time,
            ),
        );
        let mut writer = TimeWriter::new(Some(output), 0);
        if formatter
            .render(c_string_bytes(format), &mut writer)
            .is_err()
        {
            return 0;
        }
        let length = writer.length();
        if let Some(terminator) = writer
            .output_mut()
            .as_mut()
            .and_then(|bytes| bytes.get_mut(length))
        {
            *terminator = 0;
        }
        length
    }

    /// Owns the clock display bytes with `window_clock_draw_screen()`'s 64-byte buffer limit.
    /// Overflow keeps only the prefix exposed before the first NUL in the initially zeroed buffer.
    ///
    /// ```
    /// use soma_time::conversion::gmtime;
    /// use soma_time::time_locale::TimeLocale;
    /// assert_eq!(gmtime(0).format_clock(b"%H:%M", TimeLocale::POSIX), b"00:00");
    /// ```
    pub fn format_clock(&self, format: &[u8], locale: TimeLocale) -> Vec<u8> {
        let mut buffer = [0u8; 64];
        self.format_into(format, locale, &mut buffer);
        let mut output = Vec::with_capacity(buffer.len());
        output.extend_from_slice(c_string_bytes(&buffer));
        output
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pure_rust_locales::Locale;
    use soma_test_harness::child_test::ChildTest;

    use super::*;
    use crate::conversion::{ctime, gmtime, localtime};

    #[test]
    fn extended_utc_calendar_preserves_glibc_year_and_iso_fields() {
        // Frozen from glibc, including its signed-int overflow in strftime's year arithmetic.
        for (timestamp, year, expected) in [
            (253370764800, 8099, "9999|99|99|9998|98|53|9999-01-01|00:00:00|001|5"),
            (253402300799, 8099, "9999|99|99|9999|99|52|9999-12-31|23:59:59|365|5"),
            (253402300800, 8100, "10000|100|00|9999|99|52|10000-01-01|00:00:00|001|6"),
            (3093527980800, 98100, "100000|1000|00|99999|99|52|100000-01-01|00:00:00|001|6"),
            (
                67768036191676799,
                i32::MAX,
                "-2147481749|-21474818|47|-2147481748|52|01|-2147481749-12-31|23:59:59|365|3",
            ),
            (
                -67768040609740800,
                i32::MIN,
                "-2147481748|-21474818|52|-2147481748|52|01|-2147481748-01-01|00:00:00|001|4",
            ),
            (-3217862419200, -101900, "-100000|-1000|00|-100001|99|52|-100000-01-01|00:00:00|001|6"),
        ] {
            let calendar = gmtime(timestamp);
            assert_eq!(calendar.year(), year, "timestamp={timestamp}");
            let mut output = [0; 256];
            let length = calendar.format_into(b"%Y|%C|%y|%G|%g|%V|%F|%T|%j|%w", TimeLocale::POSIX, &mut output);
            assert_eq!(&output[..length], expected.as_bytes(), "timestamp={timestamp}");
            assert_eq!(calendar.format_clock(b"literal", TimeLocale::POSIX), b"literal");
        }
        for timestamp in [67768036191676800, -67768040609740801, i64::MAX, i64::MIN] {
            let mut output = [0; 16];
            assert_eq!(gmtime(timestamp).format_into(b"literal", TimeLocale::POSIX, &mut output), 0);
            assert_eq!(output, [0; 16], "timestamp={timestamp}");
        }
    }

    #[test]
    fn extended_years_keep_padding_composites_and_era_fallback() {
        let calendar = gmtime(3093527980800);
        let mut output = [0; 256];
        let length = calendar.format_into(
            b"%Y|%8Y|%_8Y|%-8Y|%C|%8C|%G|%y|%g|%j|%F|%c|%EY|%EC|%Ey",
            TimeLocale::POSIX,
            &mut output,
        );
        assert_eq!(&output[..length], b"100000|00100000|  100000|  100000|1000|00001000|99999|00|99|001|100000-01-01|Sat Jan  1 00:00:00 100000|100000|1000|00");
    }

    #[test]
    fn extended_local_calendar_keeps_future_rules_and_historical_offsets() {
        use std::env;
        const TEST: &str = "calendar::tests::extended_local_calendar_keeps_future_rules_and_historical_offsets";
        let Ok(zone) = env::var("SOMA_EXTENDED_TIME_ZONE") else {
            for zone in ["UTC", "America/New_York", "EST5EDT,M3.2.0/2,M11.1.0/2"] {
                let output = ChildTest::new(TEST)
                    .env("TZ", zone)
                    .env("SOMA_EXTENDED_TIME_ZONE", zone)
                    .output();
                assert!(
                    output
                        .status
                        .success(),
                    "{zone}: {} {}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };
        let cases = if zone == "UTC" {
            vec![
                (253402300800, "10000-01-01 00:00:00 +0000 UTC"),
                (3093527980800, "100000-01-01 00:00:00 +0000 UTC"),
                (3093543619200, "100000-06-30 00:00:00 +0000 UTC"),
                (67768036191676799, "-2147481749-12-31 23:59:59 +0000 UTC"),
                (-67768040609740800, "-2147481748-01-01 00:00:00 +0000 UTC"),
            ]
        } else {
            vec![
                (253402300800, "9999-12-31 19:00:00 -0500 EST"),
                (253402318800, "10000-01-01 00:00:00 -0500 EST"),
                (3093527980800, "99999-12-31 19:00:00 -0500 EST"),
                (3093543619200, "100000-06-29 20:00:00 -0400 EDT"),
                (67768036175779200, "-2147481749-06-30 19:00:00 -0500 EST"),
                (
                    if zone == "America/New_York" {
                        67768036191694799
                    } else {
                        67768036191676799
                    },
                    if zone == "America/New_York" {
                        "-2147481749-12-31 23:59:59 -0500 EST"
                    } else {
                        "-2147481749-12-31 18:59:59 -0500 EST"
                    },
                ),
                (
                    -3217862419200,
                    if zone == "America/New_York" {
                        "-100001-12-31 19:03:58 -0456 LMT"
                    } else {
                        "-100001-12-31 19:00:00 -0500 EST"
                    },
                ),
                (
                    -3217846780800,
                    if zone == "America/New_York" {
                        "-100000-06-29 19:03:58 -0456 LMT"
                    } else {
                        "-100000-06-29 19:00:00 -0500 EST"
                    },
                ),
            ]
        };
        for (timestamp, expected) in cases {
            let calendar = localtime(timestamp);
            assert!(calendar.is_convertible(), "{zone}: {timestamp}");
            assert_eq!(
                calendar.format_clock(b"%F %T %z %Z", TimeLocale::POSIX),
                expected.as_bytes(),
                "{zone}: {timestamp}"
            );
        }
        let (maximum, minimum) = match zone.as_str() {
            "UTC" => (67768036191676799, -67768040609740800),
            "America/New_York" => (67768036191694799, -67768040609723038),
            _ => (67768036191676799, -67768040609722800),
        };
        for timestamp in [maximum, minimum] {
            assert!(localtime(timestamp).is_convertible(), "{zone}: {timestamp}");
        }
        for timestamp in [maximum + 1, minimum - 1, i64::MIN, i64::MAX] {
            assert!(!localtime(timestamp).is_convertible(), "{zone}: {timestamp}");
            assert!(
                localtime(timestamp)
                    .format_clock(b"literal", TimeLocale::POSIX)
                    .is_empty()
            );
        }
    }

    mod glibc_contract {
        use super::*;

        // Frozen from glibc 2.43, not from the replacement formatter. Each row
        // covers conversions, flags/widths, modifiers, and composite/raw formats.
        const EXPECTED: [[[u64; 4]; 4]; 3] = [
            [
                [7257751495187919599, 15521598019919160653, 483506227604447771, 7560891108115353670],
                [16659725232665213067, 15934114894241046365, 16461980120482725865, 6023345803033207801],
                [5214006173605600508, 2971170099476480425, 6050121077004093305, 11609166000151480113],
                [5511217024607032833, 7719699415178275061, 14370976521491403705, 10572451753406304635],
            ],
            [
                [3023165617881472189, 5843468510300837341, 4637231022599718833, 450242935169144242],
                [9120827950932985460, 10332592277706114229, 15487377693114342286, 11588511970466261142],
                [7251705211730892831, 14906207822087047273, 4023195479078584480, 17190261857779901960],
                [8362886708155575181, 12927289296968744261, 2817957667253194215, 9909974970591545777],
            ],
            [
                [11174553624305155256, 11253973954171581245, 4158035952674268310, 2173189140250537722],
                [14356614326523027978, 3501074138546928381, 12314725425616113603, 4361729177780805579],
                [2971428711282452455, 4907081879806600353, 11006848689194828654, 6010693102391936724],
                [171654517412373188, 17333295388460274237, 8813609016257981845, 15512793347505883767],
            ],
        ];

        fn digest(hash: &mut u64, bytes: &[u8]) {
            for byte in bytes
                .iter()
                .copied()
                .chain([255])
            {
                *hash = (*hash ^ u64::from(byte)).wrapping_mul(1099511628211);
            }
        }

        /// Given isolated locale/TZ environments, every format retains frozen glibc bytes.
        #[test]
        fn locale_timezone_corpus() {
            use std::env;
            let locales = ["C", "POSIX", "C.utf8", "en_US.utf8", "zh_CN.utf8"];
            let zones =
                ["UTC", "Asia/Shanghai", "America/New_York", "Europe/Berlin", "EST5EDT,M3.2.0/2,M11.1.0/2"];
            let Ok(case) = env::var("SOMA_TIME_CASE") else {
                for (locale_index, locale) in locales
                    .iter()
                    .enumerate()
                {
                    for (zone_index, zone) in zones
                        .iter()
                        .enumerate()
                    {
                        let output = ChildTest::new("calendar::tests::glibc_contract::locale_timezone_corpus")
                            .env("SOMA_TIME_CASE", format!("{locale_index}:{zone_index}"))
                            .env("LC_ALL", locale)
                            .env("TZ", zone)
                            .timeout(Duration::from_secs(20))
                            .output();
                        assert!(
                            output
                                .status
                                .success(),
                            "{locale} {zone}: {} {}",
                            String::from_utf8_lossy(&output.stdout),
                            String::from_utf8_lossy(&output.stderr)
                        );
                    }
                }
                return;
            };
            let (locale_index, zone_index) = case
                .split_once(':')
                .unwrap();
            let locale_index: usize = locale_index
                .parse()
                .unwrap();
            let zone_index: usize = zone_index
                .parse()
                .unwrap();
            let locale_row = locale_index.saturating_sub(2);
            let zone_row = if zone_index == 4 { 2 } else { zone_index };
            let mut hashes = [14695981039346656037; 4];
            let locale = TimeLocale::from_environment();
            let timestamps = [
                -2208988800,
                -1,
                0,
                951782400,
                1609459200,
                1615705199,
                1615705200,
                1636264799,
                1636264800,
                1616893199,
                1616893200,
                1635641999,
                1635642000,
                2147483647,
                2147483648,
                253402214400,
            ];
            for timestamp in timestamps {
                let calendar = localtime(timestamp);
                let mut output = [0; 4096];
                let mut formatted = |hash: &mut u64, format: &[u8]| {
                    let length = calendar.format_into(format, locale, &mut output);
                    digest(hash, &output[..length]);
                };
                for conversion in b"aAbBhCcCdDeFgGhHIjklmMnNpPrRsStTuUVwWxXyYzZ+q%" {
                    formatted(&mut hashes[0], &[b'%', *conversion]);
                    for flag in ["-", "_", "0", "^", "#", "_0", "0_", "-0", "^-", "#^"] {
                        for width in ["", "1", "6", "15"] {
                            let format = format!("%{flag}{width}{}", char::from(*conversion));
                            formatted(&mut hashes[1], format.as_bytes());
                        }
                    }
                    for modifier in b"EO" {
                        formatted(&mut hashes[2], &[b'%', *modifier, *conversion]);
                    }
                }
                for format in [
                    b"%".as_slice(),
                    b"%E",
                    b"%O",
                    b"%_6q",
                    b"%0",
                    b"%123",
                    b"%%-\xff",
                    b"%F %T %z %Z",
                    b"%Ec|%Ex|%EX|%Od|%Oy",
                ] {
                    formatted(&mut hashes[3], format);
                }
                digest(&mut hashes[3], &ctime(timestamp));
            }
            assert_eq!(
                hashes, EXPECTED[locale_row][zone_row],
                "{} {}",
                locales[locale_index], zones[zone_index]
            );
        }
    }

    mod buffer_contract {
        use super::*;

        /// Given raw format bytes and a signed UTC timestamp, when formatted, then bytes and time survive intact.
        #[test]
        fn raw_format_bytes_are_preserved_with_calendar_fields() {
            // Given
            let calendar = gmtime(-1);
            let mut output = [0; 32];
            // When
            let length = calendar.format_into(b"raw-\xff|%F", TimeLocale::POSIX, &mut output);
            // Then
            assert_eq!(&output[..length], b"raw-\xff|1969-12-31");
            assert_eq!(output[length], 0);
            assert_eq!(calendar.format_clock(b"raw-\xff|%F", TimeLocale::POSIX), &output[..length]);
        }

        #[test]
        fn terminator_counts_towards_capacity_and_failure_keeps_written_prefix() {
            let calendar = gmtime(0);
            let mut output = [0; 5];
            assert_eq!(calendar.format_into(b"", TimeLocale::POSIX, &mut output), 0);
            assert_eq!(calendar.format_into(b"1234", TimeLocale::POSIX, &mut output), 4);
            assert_eq!(&output, b"1234\0");
            assert_eq!(calendar.format_into(b"x", TimeLocale::POSIX, &mut []), 0);
            output.fill(0);
            assert_eq!(calendar.format_into(b"ab%Y", TimeLocale::POSIX, &mut output), 0);
            assert_eq!(&output, b"ab\0\0\0");
        }

        /// Given each conversion stage, when capacity is exhausted, then its original commit boundary survives.
        #[test]
        fn conversion_stages_preserve_their_partial_write_boundaries() {
            // Given: UTC epoch is Thursday, January 1, with a positive zero offset.
            let calendar = gmtime(0);
            let cases = [
                (b"ab%5a".as_slice(), b"ab  Thu".as_slice(), 0, b"ab".as_slice()),
                (b"ab%12F".as_slice(), b"ab  1970-01-01".as_slice(), 0, b"ab".as_slice()),
                (b"ab%Y".as_slice(), b"ab1970".as_slice(), 0, b"ab".as_slice()),
                (b"ab%z".as_slice(), b"ab+0000".as_slice(), 4, b"ab+".as_slice()),
                (b"ab%e".as_slice(), b"ab 1".as_slice(), 4, b"ab ".as_slice()),
                (b"ab%Ea".as_slice(), b"ab%Ea".as_slice(), 0, b"ab".as_slice()),
            ];
            for (format, complete, partial_capacity, partial) in cases {
                for capacity in 3..=complete.len() + 1 {
                    let mut output = [0; 32];
                    // When
                    let length = calendar.format_into(format, TimeLocale::POSIX, &mut output[..capacity]);
                    // Then
                    if capacity > complete.len() {
                        assert_eq!(length, complete.len(), "format={format:?} capacity={capacity}");
                        assert_eq!(&output[..length], complete);
                        assert_eq!(output[length], 0);
                        continue;
                    }
                    assert_eq!(length, 0, "format={format:?} capacity={capacity}");
                    let prefix = if partial_capacity != 0 && capacity >= partial_capacity {
                        partial
                    } else {
                        b"ab"
                    };
                    assert_eq!(&output[..prefix.len()], prefix, "format={format:?} capacity={capacity}");
                    assert!(
                        output[prefix.len()..]
                            .iter()
                            .all(|byte| *byte == 0)
                    );
                }
            }
        }

        #[test]
        fn utc_calendar_retains_signed_seconds_and_clock_fields() {
            let calendar = gmtime(-1);
            assert_eq!(calendar.year(), 69);
            assert_eq!(calendar.month(), 11);
            assert_eq!(calendar.hour(), 23);
            assert_eq!(calendar.second(), 59);
            assert_eq!(
                calendar.format_clock(b"%F %T %z %Z", TimeLocale::POSIX),
                b"1969-12-31 23:59:59 +0000 GMT"
            );
        }
    }

    mod locale_conversions {
        use super::*;

        /// UTC inputs exercise locale data without requiring an installed system locale.
        fn formatted(date: &str, format: &[u8], locale: Locale) -> Vec<u8> {
            let timestamp: Timestamp = date
                .parse()
                .unwrap();
            let calendar = gmtime(timestamp.as_second());
            let mut output = [0; 512];
            let length = calendar.format_into(format, TimeLocale::new(locale), &mut output);
            output[..length].to_vec()
        }

        /// Given locales without eras, when E conversions are used, then the plain formats are retained.
        #[test]
        fn missing_eras_use_plain_conversions() {
            // Given
            let calendar = gmtime(951827696);
            for locale in [Locale::POSIX, Locale::en_US, Locale::zh_CN] {
                let mut plain = [0; 512];
                let mut era = [0; 512];

                // When
                let plain_len = calendar.format_into(b"%c|%C|%x|%X|%y|%Y", TimeLocale::new(locale), &mut plain);
                let era_len =
                    calendar.format_into(b"%Ec|%EC|%Ex|%EX|%Ey|%EY", TimeLocale::new(locale), &mut era);

                // Then
                assert_eq!(&era[..era_len], &plain[..plain_len], "locale={locale:?}");
            }
        }

        /// Given Russian calendar data, when plain months are formatted, then the inflected month is unchanged.
        /// This expectation comes from the crate data and glibc rules; no installed ru_RU oracle is available.
        #[test]
        fn plain_months_keep_the_calendar_form() {
            // Given
            let calendar = gmtime(0);
            let mut output = [0; 64];

            // When
            let length = calendar.format_into(b"%B|%b|%h", TimeLocale::new(Locale::ru_RU), &mut output);

            // Then
            assert_eq!(&output[..length], "января|янв|янв".as_bytes());
        }

        /// Given Japanese era transitions, when E formats are used, then date bounds and first-year labels apply.
        /// Expected bytes use glibc's rules and crate data; no installed ja_JP oracle is available.
        #[test]
        fn japanese_eras_include_both_transition_dates() {
            // Given
            for (date, expected) in [
                ("1989-01-07T12:34:56Z", "昭和|64|昭和64年"),
                ("1989-01-08T12:34:56Z", "平成|01|平成元年"),
                ("2019-04-30T12:34:56Z", "平成|31|平成31年"),
                ("2019-05-01T12:34:56Z", "令和|01|令和元年"),
                ("2020-01-01T12:34:56Z", "令和|02|令和02年"),
            ] {
                // When / Then
                assert_eq!(formatted(date, b"%EC|%Ey|%EY", Locale::ja_JP), expected.as_bytes(), "date={date}");
            }
        }

        /// Given Japanese composite formats, when expanded, then era date templates coexist with plain time.
        /// Expected bytes use glibc's rules and crate data; no installed ja_JP oracle is available.
        #[test]
        fn era_composites_keep_time_fallback_and_padding() {
            // Given
            let date = "2019-05-01T12:34:56Z";

            // When / Then
            assert_eq!(
                formatted(date, b"%Ec|%Ex|%EX", Locale::ja_JP),
                "令和元年05月01日 12時34分56秒|令和元年05月01日|12時34分56秒".as_bytes()
            );
            assert_eq!(formatted("2020-01-01T12:34:56Z", b"%_4Ey|%-Ey|%04Ey", Locale::ja_JP), b"   2|2|0002");
        }

        /// Given a backwards era and a BC origin, when its year is formatted, then direction and no-year-zero apply.
        /// Expected bytes use glibc's rules and crate data, not an installed locale oracle.
        #[test]
        fn reverse_eras_and_bc_origins_count_years_in_the_declared_direction() {
            // Given / When / Then
            assert_eq!(
                formatted("1910-01-01T12:34:56Z", b"%EC|%Ey|%EY", Locale::zh_TW),
                "民前|02|民前02年".as_bytes()
            );
            assert_eq!(
                formatted("2020-01-01T12:34:56Z", b"%EC|%Ey|%EY", Locale::th_TH),
                "พ.ศ.|2563|พ.ศ. 2563".as_bytes()
            );
            assert_eq!(formatted("0000-12-31T12:34:56Z", b"%EC|%Ey", Locale::ja_JP), "紀元前|01".as_bytes());
            assert_eq!(formatted("-000001-12-31T12:34:56Z", b"%EC|%Ey", Locale::ja_JP), "紀元前|02".as_bytes());
        }

        /// Given Russian standalone months, when O is used, then full and abbreviated alternate names are selected.
        /// Expected bytes use crate data and glibc's rules; no installed ru_RU oracle is available.
        #[test]
        fn alternate_months_select_standalone_names_and_missing_data_falls_back() {
            // Given
            let date = "2020-05-01T12:34:56Z";

            // When / Then
            assert_eq!(formatted(date, b"%B|%OB|%b|%Ob|%Oh", Locale::ru_RU), "мая|Май|мая|май|май".as_bytes());
            assert_eq!(formatted(date, b"%B|%OB|%b|%Ob|%Oh", Locale::POSIX), b"May|May|May|May|May");
        }
    }
}
