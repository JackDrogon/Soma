//! A locale's LC_TIME names and templates, as `pure-rust-locales` defines them, read from generated tables that hold
//! no pointers. The crate's own `&str` arrays put every locale's names into `.data.rel.ro`, which ld.so relocates page
//! by page at every exec although a process formats with one locale; ids into one text blob need no relocation.

use std::ops::Range;

use pure_rust_locales::Locale;

mod data;

/// One locale's LC_TIME fields as string ids into `data::BOUNDS`; list fields are ranges of `data::LISTS`.
/// Field names follow the crate's constants (`ABDAY` is `abday`).
struct LcTimeRecord {
    abday: [u16; 7],
    day: [u16; 7],
    abmon: [u16; 12],
    mon: [u16; 12],
    ab_alt_mon: Option<[u16; 12]>,
    alt_mon: Option<[u16; 12]>,
    am_pm: [u16; 2],
    alt_digits: Option<Range<u16>>,
    era: Option<Range<u16>>,
    d_t_fmt: u16,
    d_fmt: u16,
    t_fmt: u16,
    t_fmt_ampm: u16,
    era_d_t_fmt: Option<u16>,
    era_d_fmt: Option<u16>,
    era_t_fmt: Option<u16>,
}

/// The LC_TIME fields of one locale; each accessor returns what `locale_match!(locale => LC_TIME::<FIELD>)` gives.
#[derive(Clone, Copy)]
pub(super) struct LcTime(&'static LcTimeRecord);

impl LcTime {
    /// The generated records follow the crate's declaration order, which is what `as usize` numbers.
    pub(super) fn new(locale: Locale) -> Self {
        Self(&data::RECORDS[locale as usize])
    }

    /// `ABDAY[weekday]`, Sunday first.
    pub(super) fn abday(self, weekday: usize) -> &'static str {
        text(
            self.0
                .abday[weekday],
        )
    }

    /// `DAY[weekday]`, Sunday first.
    pub(super) fn day(self, weekday: usize) -> &'static str {
        text(
            self.0
                .day[weekday],
        )
    }

    /// `ABMON[month]`, January first.
    pub(super) fn abmon(self, month: usize) -> &'static str {
        text(
            self.0
                .abmon[month],
        )
    }

    /// `MON[month]`, January first.
    pub(super) fn mon(self, month: usize) -> &'static str {
        text(
            self.0
                .mon[month],
        )
    }

    /// `AB_ALT_MON[month]`, absent when the locale has no alternative abbreviations.
    pub(super) fn ab_alt_mon(self, month: usize) -> Option<&'static str> {
        self.0
            .ab_alt_mon
            .map(|names| text(names[month]))
    }

    /// `ALT_MON[month]`, absent when the locale has no alternative month names.
    pub(super) fn alt_mon(self, month: usize) -> Option<&'static str> {
        self.0
            .alt_mon
            .map(|names| text(names[month]))
    }

    /// `AM_PM[0]` before noon, `AM_PM[1]` from noon.
    pub(super) fn am_pm(self, pm: bool) -> &'static str {
        text(
            self.0
                .am_pm[usize::from(pm)],
        )
    }

    /// `ALT_DIGITS[value]`, absent when the locale has no alternative digits or none for `value`.
    pub(super) fn alt_digit(self, value: usize) -> Option<&'static str> {
        let digits = list(
            self.0
                .alt_digits
                .clone()?,
        );
        digits
            .get(value)
            .map(|&id| text(id))
    }

    /// The `ERA` entries in the locale's order, absent when it defines no eras.
    pub(super) fn era(self) -> Option<impl Iterator<Item = &'static str>> {
        let entries = list(
            self.0
                .era
                .clone()?,
        );
        Some(
            entries
                .iter()
                .map(|&id| text(id)),
        )
    }

    /// `D_T_FMT`.
    pub(super) fn d_t_fmt(self) -> &'static str {
        text(
            self.0
                .d_t_fmt,
        )
    }

    /// `D_FMT`.
    pub(super) fn d_fmt(self) -> &'static str {
        text(
            self.0
                .d_fmt,
        )
    }

    /// `T_FMT`.
    pub(super) fn t_fmt(self) -> &'static str {
        text(
            self.0
                .t_fmt,
        )
    }

    /// `T_FMT_AMPM`.
    pub(super) fn t_fmt_ampm(self) -> &'static str {
        text(
            self.0
                .t_fmt_ampm,
        )
    }

    /// `ERA_D_T_FMT`.
    pub(super) fn era_d_t_fmt(self) -> Option<&'static str> {
        self.0
            .era_d_t_fmt
            .map(text)
    }

    /// `ERA_D_FMT`.
    pub(super) fn era_d_fmt(self) -> Option<&'static str> {
        self.0
            .era_d_fmt
            .map(text)
    }

    /// `ERA_T_FMT`.
    pub(super) fn era_t_fmt(self) -> Option<&'static str> {
        self.0
            .era_t_fmt
            .map(text)
    }
}

/// String `id` of the generated text blob.
fn text(id: u16) -> &'static str {
    let id = usize::from(id);
    &data::TEXT[data::BOUNDS[id] as usize..data::BOUNDS[id + 1] as usize]
}

/// The string ids of one list field.
fn list(range: Range<u16>) -> &'static [u16] {
    &data::LISTS[usize::from(range.start)..usize::from(range.end)]
}

#[cfg(test)]
mod tests {
    use pure_rust_locales::locale_match;

    use super::*;

    /// Given every generated record, when read through the accessors, then each field equals the crate's constant.
    #[test]
    fn every_locale_field_matches_the_locale_crate() {
        for (index, name) in data::names::NAMES
            .into_iter()
            .enumerate()
        {
            // Given
            let locale: Locale = name
                .parse()
                .unwrap();
            assert_eq!(locale as usize, index, "{name} is out of declaration order");
            // When
            let lc_time = LcTime::new(locale);
            // Then
            for weekday in 0..7 {
                assert_eq!(lc_time.abday(weekday), locale_match!(locale => LC_TIME::ABDAY)[weekday], "{name}");
                assert_eq!(lc_time.day(weekday), locale_match!(locale => LC_TIME::DAY)[weekday], "{name}");
            }
            for month in 0..12 {
                assert_eq!(lc_time.abmon(month), locale_match!(locale => LC_TIME::ABMON)[month], "{name}");
                assert_eq!(lc_time.mon(month), locale_match!(locale => LC_TIME::MON)[month], "{name}");
                let ab_alt_mon = locale_match!(locale => LC_TIME::AB_ALT_MON).map(|names| names[month]);
                assert_eq!(lc_time.ab_alt_mon(month), ab_alt_mon, "{name}");
                let alt_mon = locale_match!(locale => LC_TIME::ALT_MON).map(|names| names[month]);
                assert_eq!(lc_time.alt_mon(month), alt_mon, "{name}");
            }
            let am_pm = locale_match!(locale => LC_TIME::AM_PM);
            assert_eq!([lc_time.am_pm(false), lc_time.am_pm(true)], [am_pm[0], am_pm[1]], "{name}");
            let digits = locale_match!(locale => LC_TIME::ALT_DIGITS).unwrap_or(&[]);
            for value in 0..=digits.len() {
                assert_eq!(
                    lc_time.alt_digit(value),
                    digits
                        .get(value)
                        .copied(),
                    "{name}"
                );
            }
            assert_eq!(
                lc_time
                    .era()
                    .map(Iterator::collect::<Vec<_>>),
                locale_match!(locale => LC_TIME::ERA).map(<[&str]>::to_vec),
                "{name}"
            );
            assert_eq!(lc_time.d_t_fmt(), locale_match!(locale => LC_TIME::D_T_FMT), "{name}");
            assert_eq!(lc_time.d_fmt(), locale_match!(locale => LC_TIME::D_FMT), "{name}");
            assert_eq!(lc_time.t_fmt(), locale_match!(locale => LC_TIME::T_FMT), "{name}");
            assert_eq!(lc_time.t_fmt_ampm(), locale_match!(locale => LC_TIME::T_FMT_AMPM), "{name}");
            assert_eq!(lc_time.era_d_t_fmt(), locale_match!(locale => LC_TIME::ERA_D_T_FMT), "{name}");
            assert_eq!(lc_time.era_d_fmt(), locale_match!(locale => LC_TIME::ERA_D_FMT), "{name}");
            assert_eq!(lc_time.era_t_fmt(), locale_match!(locale => LC_TIME::ERA_T_FMT), "{name}");
        }
    }
}
