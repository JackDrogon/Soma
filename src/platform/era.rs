use jiff::civil::Date;
use pure_rust_locales::{Locale, locale_match};

/// The era year and borrowed static name/template selected at the formatting boundary.
/// Nested templates reuse this selection for the same date rather than selecting another era.
pub(super) struct Era {
    pub year: i64,
    pub name: &'static str,
    pub format: &'static str,
}

impl Era {
    /// Selects the first locale era whose inclusive date range contains `date`.
    /// Returns `None` for missing data or no match; trusted crate data must follow the POSIX era grammar.
    pub(super) fn for_date(year: i64, date: Date, locale: Locale) -> Option<Self> {
        let entries = locale_match!(locale => LC_TIME::ERA)?;
        let current = (year, i64::from(date.month()), i64::from(date.day()));
        for entry in entries {
            let mut fields = entry.splitn(6, ':');
            let [direction, offset, start, end, name, format] = std::array::from_fn(|_| {
                fields
                    .next()
                    .expect("complete locale era")
            });
            let offset: i64 = offset
                .parse()
                .expect("numeric era offset");
            let start = Self::date(start);
            let end = Self::date(end);
            if current < start.min(end) || current > start.max(end) {
                continue;
            }
            let direction = if (start <= end) == (direction == "+") { 1 } else { -1 };
            return Some(Self {
                year: offset + (current.0 - start.0) * direction,
                name,
                format,
            });
        }
        None
    }

    /// Parses a trusted locale era date, mapping open bounds and BC years to astronomical years.
    /// Locale entries must contain numeric year/month/day fields unless they are `-*` or `+*`.
    fn date(text: &str) -> (i64, i64, i64) {
        match text {
            "-*" => return (i64::MIN, 0, 0),
            "+*" => return (i64::MAX, 0, 0),
            _ => {}
        }
        let mut fields = text.split('/');
        let [year, month, day] = std::array::from_fn(|_| {
            fields
                .next()
                .expect("complete locale era date")
        });
        let year: i64 = year
            .parse()
            .expect("numeric era year");
        // POSIX era dates call 1 BC year -1; Jiff and struct tm use astronomical year zero.
        let year = year + i64::from(year < 0);
        let month = month
            .parse()
            .expect("numeric era month");
        let day = day
            .parse()
            .expect("numeric era day");
        (year, month, day)
    }
}
