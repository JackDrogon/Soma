use super::era::Era;
use super::spec::Spec;
use super::time_writer::{BufferFull, TimeWriter};
use jiff::civil::{Date, DateTime};
use pure_rust_locales::{Locale, locale_match};

/// One immutable formatting context: captured civil fields, Unix seconds, offset, locale and era.
/// Borrows only the zone abbreviation; recursive templates share all context and use caller-owned writers.
pub(super) struct Formatter<'a> {
    datetime: DateTime,
    /// Original years since 1900, independent of the representative civil date's cycle.
    year: i32,
    timestamp: i64,
    offset: i32,
    zone: &'a str,
    locale: Locale,
    era: Option<Era>,
}

impl<'a> Formatter<'a> {
    /// Captures calendar values and the borrowed zone name for recursive formatting.
    pub(crate) fn new(
        datetime: DateTime,
        year: i32,
        timestamp: i64,
        offset: i32,
        zone: &'a str,
        locale: Locale,
        era: Option<Era>,
    ) -> Self {
        Self {
            datetime,
            year,
            timestamp,
            offset,
            zone,
            locale,
            era,
        }
    }

    /// Appends raw format bytes and conversions, recursively expanding locale templates.
    /// Unknown conversions keep their full spelling and width; `BufferFull` preserves committed prefixes.
    pub(super) fn render(
        &self,
        format: &[u8],
        writer: &mut TimeWriter<'_>,
    ) -> std::result::Result<(), BufferFull> {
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

    /// Rejects invalid modifiers, then tries text, recursive templates and numbers in that order.
    /// Returns false for a literal fallback; accepted-but-ignored modifiers and partial writes mirror glibc.
    fn conversion(
        &self,
        conversion: u8,
        spec: Spec,
        writer: &mut TimeWriter<'_>,
    ) -> std::result::Result<bool, BufferFull> {
        let invalid = match spec.modifier {
            b'E' => b"aAbBhDdFeFgGHIjklmMSUVWw".contains(&conversion),
            b'O' => b"aAcDFxXY".contains(&conversion),
            _ => false,
        };
        if invalid {
            return Ok(false);
        }
        let datetime = self.datetime;
        let date = datetime.date();
        let weekday = date
            .weekday()
            .to_sunday_zero_offset() as usize;
        let month = (date.month() - 1) as usize;
        let hour = datetime.hour();
        if self.text(conversion, spec, writer, weekday, month, hour)?
            || self.template(conversion, spec, writer)?
        {
            return Ok(true);
        }
        self.numeric(conversion, spec, writer, date, weekday, hour)
    }

    /// Writes locale names, era names and literal conversions with their text-only case rules.
    /// Calendar indices must come from this context; returns false when no text applies, including missing eras.
    fn text(
        &self,
        conversion: u8,
        mut spec: Spec,
        writer: &mut TimeWriter<'_>,
        weekday: usize,
        month: usize,
        hour: i8,
    ) -> std::result::Result<bool, BufferFull> {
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
        Ok(false)
    }

    /// Measures, reserves, pads and renders a recursive template before applying uppercase.
    /// Era templates precede plain fallbacks; returns false without writing when no template applies.
    /// The composite reserve preserves earlier bytes on `BufferFull`, including in nested templates.
    fn template(
        &self,
        conversion: u8,
        spec: Spec,
        writer: &mut TimeWriter<'_>,
    ) -> std::result::Result<bool, BufferFull> {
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
            let mut measure = TimeWriter::new(None, 0);
            self.render(template.as_bytes(), &mut measure)?;
            let length = measure.length();
            let width = spec.width;
            writer.reserve(length.max(width))?;
            let start = writer.length();
            writer.padding(width.saturating_sub(length), if spec.pad == b'0' { b'0' } else { b' ' })?;
            self.render(template.as_bytes(), writer)?;
            let end = writer.length();
            if spec.uppercase
                && let Some(output) = writer.output_mut()
            {
                output[start..end].make_ascii_uppercase();
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Writes calendar numbers, preferring nonempty O-modifier alternate digits when available.
    /// Calendar fields must come from this context; unknown conversions return false without writing.
    /// `%z` deliberately commits its sign separately, so `BufferFull` may leave that sign in the prefix.
    fn numeric(
        &self,
        conversion: u8,
        mut spec: Spec,
        writer: &mut TimeWriter<'_>,
        date: Date,
        weekday: usize,
        hour: i8,
    ) -> std::result::Result<bool, BufferFull> {
        let datetime = self.datetime;
        // glibc uses signed int arithmetic here, even when localtime's full year exceeds INT_MAX.
        let year = self
            .year
            .wrapping_add(1900);
        let (iso_year, iso_week) = self.iso_year_week(date, weekday);
        let ordinal = i64::from(date.day_of_year());
        let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        let (value, digits, space) = match conversion {
            b'C' => (i64::from(year).div_euclid(100), 1, false),
            b'd' | b'e' => (i64::from(date.day()), 2, conversion == b'e'),
            b'g' => (i64::from(iso_year).rem_euclid(100), 2, false),
            b'G' => (i64::from(iso_year), 1, false),
            b'H' | b'k' => (i64::from(hour), 2, conversion == b'k'),
            b'I' | b'l' => (i64::from(hour12), 2, conversion == b'l'),
            b'j' => (ordinal, 3, false),
            b'm' => (i64::from(date.month()), 2, false),
            b'M' => (i64::from(datetime.minute()), 2, false),
            b's' => (self.timestamp, 1, false),
            b'S' => (i64::from(datetime.second()), 2, false),
            b'u' => (((weekday as i64 + 6) % 7) + 1, 1, false),
            b'U' => ((ordinal - 1 - weekday as i64 + 7) / 7, 2, false),
            b'V' => (iso_week, 2, false),
            b'w' => (weekday as i64, 1, false),
            b'W' => ((ordinal - 1 - (weekday as i64 + 6) % 7 + 7) / 7, 2, false),
            b'y' => {
                let year = i64::from(self.year).rem_euclid(100);
                let year = match (spec.modifier, &self.era) {
                    (b'E', Some(era)) => era.year,
                    _ => year,
                };
                (year, 2, false)
            }
            b'Y' => (i64::from(year), 1, false),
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

    /// ISO week arithmetic uses the captured weekday/ordinal but glibc's possibly wrapped year.
    /// This cannot use the representative date's ISO year at the signed-int year boundary.
    fn iso_year_week(&self, date: Date, weekday: usize) -> (i32, i64) {
        let week_days = |ordinal: i64| ordinal - (ordinal - weekday as i64 + 4).rem_euclid(7) + 3;
        let leap = |year: i32| i64::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0));
        let mut year = self
            .year
            .wrapping_add(1900);
        let ordinal = i64::from(date.day_of_year()) - 1;
        let mut days = week_days(ordinal);
        if days < 0 {
            year = year.wrapping_sub(1);
            days = week_days(ordinal + 365 + leap(year));
        } else {
            let next = week_days(ordinal - 365 - leap(year));
            if next >= 0 {
                year = year.wrapping_add(1);
                days = next;
            }
        }
        (year, days / 7 + 1)
    }
}
