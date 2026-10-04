use crate::platform::bytes::c_string_bytes;
use jiff::{
    Timestamp, ToSpan,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use pure_rust_locales::{Locale, locale_match};

/// A copyable local-field snapshot; timezone names are resolved at the formatting boundary.
#[derive(Clone, Copy)]
pub(crate) struct Calendar {
    fields: Option<CalendarFields>,
    utc: bool,
}

#[derive(Clone, Copy)]
struct CalendarFields {
    datetime: DateTime,
    timestamp: i64,
    zone_timestamp: Timestamp,
    offset: i32,
}

impl Calendar {
    fn from_timestamp(timestamp: i64, zone: TimeZone, utc: bool) -> Self {
        // Jiff reserves a timezone-offset margin at the end of year 9999.
        // Future POSIX rules repeat every Gregorian 400-year cycle, so resolve
        // that narrow margin in the preceding cycle and restore the civil year.
        let (zone_timestamp, restore_year) = match Timestamp::from_second(timestamp) {
            Ok(time) => (Some(time), false),
            Err(_) => {
                let preceding_cycle = timestamp.checked_sub(146097 * 86400);
                (preceding_cycle.and_then(|time| Timestamp::from_second(time).ok()), true)
            }
        };
        let fields = zone_timestamp.and_then(|zone_timestamp| {
            let zoned = zone_timestamp.to_zoned(zone);
            let datetime = if restore_year {
                zoned
                    .datetime()
                    .checked_add(400.years())
                    .ok()
            } else {
                Some(zoned.datetime())
            };
            datetime.map(|datetime| CalendarFields {
                datetime,
                timestamp,
                zone_timestamp,
                offset: zoned
                    .offset()
                    .seconds(),
            })
        });
        Self {
            fields,
            utc,
        }
    }

    pub(crate) fn year(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .year(),
                ) - 1900
            })
    }

    pub(crate) fn month(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .month(),
                ) - 1
            })
    }

    pub(crate) fn hour(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .hour(),
                )
            })
    }

    pub(crate) fn second(&self) -> i32 {
        self.fields
            .map_or(0, |fields| {
                i32::from(
                    fields
                        .datetime
                        .second(),
                )
            })
    }

    /// Writes locale bytes within the bound, including the terminating NUL.
    /// Zero retains strftime's empty/overflow contract and any already-written prefix.
    pub(crate) fn format_into(&self, format: &[u8], locale: TimeLocale, output: &mut [u8]) -> usize {
        let Some(fields) = self.fields else { return 0 };
        let zone = if self.utc { TimeZone::UTC } else { TimeZone::system() };
        let info = zone.to_offset_info(fields.zone_timestamp);
        let formatter = Formatter {
            datetime: fields.datetime,
            timestamp: fields.timestamp,
            offset: fields.offset,
            zone: if self.utc { "GMT" } else { info.abbreviation() },
            locale: locale.0,
            era: Era::for_date(
                fields
                    .datetime
                    .date(),
                locale.0,
            ),
        };
        let mut writer = TimeWriter {
            output: Some(output),
            length: 0,
        };
        if formatter
            .render(c_string_bytes(format), &mut writer)
            .is_err()
        {
            return 0;
        }
        let length = writer.length;
        if let Some(terminator) = writer
            .output
            .as_mut()
            .and_then(|bytes| bytes.get_mut(length))
        {
            *terminator = 0;
        }
        length
    }

    /// Owns a clock display's locale bytes with the C clock-mode buffer's 64-byte limit.
    pub(crate) fn format_clock(&self, format: &[u8], locale: TimeLocale) -> Vec<u8> {
        let mut buffer = [0u8; 64];
        self.format_into(format, locale, &mut buffer);
        let mut output = Vec::with_capacity(buffer.len());
        output.extend_from_slice(c_string_bytes(&buffer));
        output
    }
}

/// Resolves TZ or the system zoneinfo at the conversion boundary.
pub(crate) fn localtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::system(), false)
}

/// UTC calendars use GMT, matching gmtime's abbreviation rather than TZ's UTC name.
pub(crate) fn gmtime(timestamp: i64) -> Calendar {
    Calendar::from_timestamp(timestamp, TimeZone::UTC, true)
}

/// ctime is an English, locale-independent representation with a trailing LF.
pub(crate) fn ctime(timestamp: i64) -> Vec<u8> {
    let calendar = localtime(timestamp);
    let mut output = [0u8; 512];
    calendar.format_into(b"%a %b %e %T %Y\n", TimeLocale::POSIX, &mut output);
    c_string_bytes(&output).to_vec()
}

/// The LC_TIME selection captured once at startup, independently of LC_CTYPE.
#[derive(Clone, Copy)]
pub(crate) struct TimeLocale(Locale);

impl TimeLocale {
    pub(crate) const POSIX: Self = Self(Locale::POSIX);

    /// Mirrors setlocale(LC_TIME, ""): the first nonempty environment category wins.
    pub(crate) fn from_environment() -> Self {
        let name = ["LC_ALL", "LC_TIME", "LANG"]
            .into_iter()
            .find_map(|key| {
                std::env::var(key)
                    .ok()
                    .filter(|value| !value.is_empty())
            });
        let Some(name) = name else { return Self::POSIX };
        let (base, modifier) = name
            .split_once('@')
            .unwrap_or((&name, ""));
        let base = base
            .split('.')
            .next()
            .unwrap();
        if modifier.is_empty() {
            return Self(
                base.parse()
                    .unwrap_or(Locale::POSIX),
            );
        }
        Self(
            format!("{base}@{modifier}")
                .parse()
                .unwrap_or(Locale::POSIX),
        )
    }
}

#[derive(Clone, Copy, Default)]
struct Spec {
    pad: u8,
    width: usize,
    uppercase: bool,
    swap_case: bool,
    modifier: u8,
}

impl Spec {
    // Keeps the glibc flag/width grammar out of the conversion rules.
    fn parse(format: &[u8], position: &mut usize) -> Self {
        let mut spec = Self::default();
        while let Some(&flag) = format.get(*position) {
            match flag {
                b'-' | b'_' | b'0' => spec.pad = flag,
                b'^' => spec.uppercase = true,
                b'#' => spec.swap_case = true,
                _ => break,
            }
            *position += 1;
        }
        while let Some(&digit) = format.get(*position) {
            if !digit.is_ascii_digit() {
                break;
            }
            spec.width = (spec.width * 10 + usize::from(digit - b'0')).min(i32::MAX as usize);
            *position += 1;
        }
        if let Some(&modifier @ (b'E' | b'O')) = format.get(*position) {
            spec.modifier = modifier;
            *position += 1;
        }
        spec
    }
}

/// The same writer measures composite formats before committing them. This
/// preserves glibc's all-or-nothing bound check for a composite without allocating.
struct TimeWriter<'a> {
    output: Option<&'a mut [u8]>,
    length: usize,
}

/// The caller keeps strftime's already-written prefix when the terminating NUL would not fit.
struct BufferFull;

impl TimeWriter<'_> {
    fn reserve(&self, length: usize) -> Result<(), BufferFull> {
        if let Some(output) = &self.output
            && length >= output.len() - self.length
        {
            return Err(BufferFull);
        }
        Ok(())
    }

    fn padding(&mut self, count: usize, byte: u8) -> Result<(), BufferFull> {
        self.reserve(count)?;
        if let Some(output) = &mut self.output {
            output[self.length..self.length + count].fill(byte);
        }
        self.length += count;
        Ok(())
    }

    fn bytes(&mut self, bytes: &[u8], spec: Spec, lowercase: bool) -> Result<(), BufferFull> {
        let padding = spec
            .width
            .saturating_sub(bytes.len());
        self.reserve(padding + bytes.len())?;
        self.padding(padding, if spec.pad == b'0' { b'0' } else { b' ' })?;
        if let Some(output) = &mut self.output {
            let destination = &mut output[self.length..self.length + bytes.len()];
            destination.copy_from_slice(bytes);
            if lowercase {
                destination.make_ascii_lowercase();
            } else if spec.uppercase {
                destination.make_ascii_uppercase();
            }
        }
        self.length += bytes.len();
        Ok(())
    }

    // Numeric padding has different commit boundaries from text padding in
    // glibc, and a zero-padded sign must precede the zeroes.
    fn number(&mut self, value: i64, digits: usize, mut spec: Spec) -> Result<(), BufferFull> {
        let mut buffer = [0; 32];
        let mut start = buffer.len();
        let mut magnitude = value.unsigned_abs();
        loop {
            start -= 1;
            buffer[start] = b'0' + (magnitude % 10) as u8;
            magnitude /= 10;
            if magnitude == 0 {
                break;
            }
        }
        if value < 0 {
            start -= 1;
            buffer[start] = b'-';
        }
        let padding = digits.saturating_sub(buffer.len() - start);
        if spec.pad != b'-' && padding != 0 {
            if spec.pad == b'_' {
                self.padding(padding, b' ')?;
                spec.width = spec
                    .width
                    .saturating_sub(padding);
            } else {
                self.reserve(digits)?;
                if value < 0 {
                    self.bytes(b"-", Spec::default(), false)?;
                    start += 1;
                }
                self.padding(padding, b'0')?;
                spec.width = 0;
            }
        }
        self.bytes(&buffer[start..], spec, false)
    }
}

/// The era selected at the formatting boundary; nested templates reuse the same date and era.
struct Era {
    year: i64,
    name: &'static str,
    format: &'static str,
}

impl Era {
    // The crate owns the POSIX era grammar; keep its parsing outside conversion dispatch.
    fn for_date(date: Date, locale: Locale) -> Option<Self> {
        let entries = locale_match!(locale => LC_TIME::ERA)?;
        let current = (i32::from(date.year()), i32::from(date.month()), i32::from(date.day()));
        for entry in entries {
            let mut fields = entry.splitn(6, ':');
            let [direction, offset, start, end, name, format] = std::array::from_fn(|_| {
                fields
                    .next()
                    .expect("complete locale era")
            });
            let offset: i32 = offset
                .parse()
                .expect("numeric era offset");
            let start = Self::date(start);
            let end = Self::date(end);
            if current < start.min(end) || current > start.max(end) {
                continue;
            }
            let direction = if (start <= end) == (direction == "+") { 1 } else { -1 };
            return Some(Self {
                year: i64::from(offset + (current.0 - start.0) * direction),
                name,
                format,
            });
        }
        None
    }

    fn date(text: &str) -> (i32, i32, i32) {
        match text {
            "-*" => return (i32::MIN, 0, 0),
            "+*" => return (i32::MAX, 0, 0),
            _ => {}
        }
        let mut fields = text.split('/');
        let [year, month, day] = std::array::from_fn(|_| {
            fields
                .next()
                .expect("complete locale era date")
        });
        let year: i32 = year
            .parse()
            .expect("numeric era year");
        // POSIX era dates call 1 BC year -1; Jiff and struct tm use astronomical year zero.
        let year = year + i32::from(year < 0);
        let month = month
            .parse()
            .expect("numeric era month");
        let day = day
            .parse()
            .expect("numeric era day");
        (year, month, day)
    }
}

struct Formatter<'a> {
    datetime: DateTime,
    timestamp: i64,
    offset: i32,
    zone: &'a str,
    locale: Locale,
    era: Option<Era>,
}

impl Formatter<'_> {
    fn render(&self, format: &[u8], writer: &mut TimeWriter<'_>) -> Result<(), BufferFull> {
        let mut position = 0;
        while let Some(&byte) = format.get(position) {
            position += 1;
            if byte != b'%' {
                writer.bytes(&[byte], Spec::default(), false)?;
                continue;
            }
            let start = position - 1;
            let spec = Spec::parse(format, &mut position);
            let conversion = format
                .get(position)
                .copied()
                .unwrap_or(0);
            position += usize::from(conversion != 0);
            if !self.conversion(conversion, spec, writer)? {
                writer.bytes(&format[start..position], spec, false)?;
            }
        }
        Ok(())
    }

    // Conversion rules mirror glibc, including modifiers that are accepted but
    // ignored. Unknown conversions retain their complete spelling and field width.
    fn conversion(
        &self,
        conversion: u8,
        mut spec: Spec,
        writer: &mut TimeWriter<'_>,
    ) -> Result<bool, BufferFull> {
        let invalid = match spec.modifier {
            b'E' => b"aAbBhDdFeFgGHIjklmMSUVWw".contains(&conversion),
            b'O' => b"aAcDFxXY".contains(&conversion),
            _ => false,
        };
        if invalid {
            return Ok(false);
        }
        let date = self
            .datetime
            .date();
        let weekday = date
            .weekday()
            .to_sunday_zero_offset() as usize;
        let month = (date.month() - 1) as usize;
        let hour = self
            .datetime
            .hour();
        let text = match conversion {
            b'a' => Some(locale_match!(self.locale => LC_TIME::ABDAY)[weekday]),
            b'A' => Some(locale_match!(self.locale => LC_TIME::DAY)[weekday]),
            b'b' | b'h' => {
                let names = locale_match!(self.locale => LC_TIME::ABMON);
                let names = if spec.modifier == b'O' {
                    locale_match!(self.locale => LC_TIME::AB_ALT_MON).unwrap_or(names)
                } else {
                    names
                };
                Some(names[month])
            }
            b'B' => {
                let names = locale_match!(self.locale => LC_TIME::MON);
                let names = if spec.modifier == b'O' {
                    locale_match!(self.locale => LC_TIME::ALT_MON).unwrap_or(names)
                } else {
                    names
                };
                Some(names[month])
            }
            b'C' if spec.modifier == b'E' => self
                .era
                .as_ref()
                .map(|era| era.name),
            b'p' | b'P' => Some(locale_match!(self.locale => LC_TIME::AM_PM)[usize::from(hour >= 12)]),
            b'Z' => Some(self.zone),
            b'n' => Some("\n"),
            b't' => Some("\t"),
            b'%' => Some("%"),
            _ => None,
        };
        if let Some(text) = text {
            let lowercase = conversion == b'P' || (spec.swap_case && b"pPZ".contains(&conversion));
            spec.uppercase |= spec.swap_case && b"aAbBh".contains(&conversion);
            writer.bytes(text.as_bytes(), spec, lowercase)?;
            return Ok(true);
        }
        let era_template = if spec.modifier == b'E' {
            match conversion {
                b'c' => locale_match!(self.locale => LC_TIME::ERA_D_T_FMT),
                b'x' => locale_match!(self.locale => LC_TIME::ERA_D_FMT),
                b'X' => locale_match!(self.locale => LC_TIME::ERA_T_FMT),
                b'Y' => self
                    .era
                    .as_ref()
                    .map(|era| era.format),
                _ => None,
            }
            .filter(|template| !template.is_empty())
        } else {
            None
        };
        let template = era_template.or_else(|| match conversion {
            b'c' => Some(locale_match!(self.locale => LC_TIME::D_T_FMT)),
            b'x' => Some(locale_match!(self.locale => LC_TIME::D_FMT)),
            b'X' => Some(locale_match!(self.locale => LC_TIME::T_FMT)),
            b'r' => {
                let template = locale_match!(self.locale => LC_TIME::T_FMT_AMPM);
                Some(if template.is_empty() { "%I:%M:%S %p" } else { template })
            }
            b'D' => Some("%m/%d/%y"),
            b'F' => Some("%Y-%m-%d"),
            b'R' => Some("%H:%M"),
            b'T' => Some("%H:%M:%S"),
            _ => None,
        });
        if let Some(template) = template {
            let mut measure = TimeWriter {
                output: None,
                length: 0,
            };
            self.render(template.as_bytes(), &mut measure)?;
            writer.reserve(
                measure
                    .length
                    .max(spec.width),
            )?;
            let start = writer.length;
            writer.padding(
                spec.width
                    .saturating_sub(measure.length),
                if spec.pad == b'0' { b'0' } else { b' ' },
            )?;
            self.render(template.as_bytes(), writer)?;
            if spec.uppercase
                && let Some(output) = &mut writer.output
            {
                output[start..writer.length].make_ascii_uppercase();
            }
            return Ok(true);
        }
        let iso = date.iso_week_date();
        let ordinal = i64::from(date.day_of_year());
        let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        let (value, digits, space) = match conversion {
            b'C' => (i64::from(date.year()).div_euclid(100), 1, false),
            b'd' | b'e' => (i64::from(date.day()), 2, conversion == b'e'),
            b'g' => (i64::from(iso.year()).rem_euclid(100), 2, false),
            b'G' => (i64::from(iso.year()), 1, false),
            b'H' | b'k' => (i64::from(hour), 2, conversion == b'k'),
            b'I' | b'l' => (i64::from(hour12), 2, conversion == b'l'),
            b'j' => (ordinal, 3, false),
            b'm' => (i64::from(date.month()), 2, false),
            b'M' => (
                i64::from(
                    self.datetime
                        .minute(),
                ),
                2,
                false,
            ),
            b's' => (self.timestamp, 1, false),
            b'S' => (
                i64::from(
                    self.datetime
                        .second(),
                ),
                2,
                false,
            ),
            b'u' => (((weekday as i64 + 6) % 7) + 1, 1, false),
            b'U' => ((ordinal - 1 - weekday as i64 + 7) / 7, 2, false),
            b'V' => (i64::from(iso.week()), 2, false),
            b'w' => (weekday as i64, 1, false),
            b'W' => ((ordinal - 1 - (weekday as i64 + 6) % 7 + 7) / 7, 2, false),
            b'y' => {
                let year = i64::from(date.year()).rem_euclid(100);
                let year = if spec.modifier == b'E' {
                    self.era
                        .as_ref()
                        .map_or(year, |era| era.year)
                } else {
                    year
                };
                (year, 2, false)
            }
            b'Y' => (i64::from(date.year()), 1, false),
            b'z' => {
                writer.bytes(if self.offset < 0 { b"-" } else { b"+" }, spec, false)?;
                let minutes = i64::from(self.offset).abs() / 60;
                (minutes / 60 * 100 + minutes % 60, 4, false)
            }
            _ => return Ok(false),
        };
        if space && spec.pad != b'0' && spec.pad != b'-' {
            spec.pad = b'_';
        }
        if spec.modifier == b'O'
            && value >= 0
            && let Some(digits) = locale_match!(self.locale => LC_TIME::ALT_DIGITS)
            && let Some(digit) = digits
                .get(value as usize)
                .filter(|digit| !digit.is_empty())
        {
            writer.bytes(digit.as_bytes(), spec, false)?;
            return Ok(true);
        }
        writer.number(value, if conversion == b's' { 1 } else { digits.max(spec.width) }, spec)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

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
            let locales = ["C", "POSIX", "C.utf8", "en_US.utf8", "zh_CN.utf8"];
            let zones =
                ["UTC", "Asia/Shanghai", "America/New_York", "Europe/Berlin", "EST5EDT,M3.2.0/2,M11.1.0/2"];
            let Ok(case) = std::env::var("SOMA_TIME_CASE") else {
                for (locale_index, locale) in locales
                    .iter()
                    .enumerate()
                {
                    for (zone_index, zone) in zones
                        .iter()
                        .enumerate()
                    {
                        let output = Command::new("/usr/bin/timeout")
                            .arg("20")
                            .arg(std::env::current_exe().unwrap())
                            .args([
                                "--exact",
                                "platform::time::tests::glibc_contract::locale_timezone_corpus",
                                "--nocapture",
                            ])
                            .env("SOMA_TIME_CASE", format!("{locale_index}:{zone_index}"))
                            .env("LC_ALL", locale)
                            .env("TZ", zone)
                            .output()
                            .unwrap();
                        assert!(
                            output
                                .status
                                .success(),
                            "{locale} {zone}: {} {}",
                            String::from_utf8_lossy(&output.stdout),
                            String::from_utf8_lossy(&output.stderr)
                        );
                        assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"));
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
            let length = calendar.format_into(format, TimeLocale(locale), &mut output);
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
                let plain_len = calendar.format_into(b"%c|%C|%x|%X|%y|%Y", TimeLocale(locale), &mut plain);
                let era_len = calendar.format_into(b"%Ec|%EC|%Ex|%EX|%Ey|%EY", TimeLocale(locale), &mut era);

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
            let length = calendar.format_into(b"%B|%b|%h", TimeLocale(Locale::ru_RU), &mut output);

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
