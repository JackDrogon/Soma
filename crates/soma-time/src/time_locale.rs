use std::env;

use pure_rust_locales::Locale;

/// The copyable LC_TIME selection captured once at startup, independently of LC_CTYPE.
/// Locale names and templates remain borrowed from the locale crate's static tables.
///
/// ```
/// use soma_time::conversion::gmtime;
/// use soma_time::time_locale::TimeLocale;
/// let locale: TimeLocale = TimeLocale::POSIX;
/// assert_eq!(gmtime(0).format_clock(b"%b", locale), b"Jan");
/// ```
#[derive(Clone, Copy)]
pub struct TimeLocale(Locale);

impl TimeLocale {
    /// The locale-independent POSIX names and templates.
    ///
    /// ```
    /// use soma_time::conversion::gmtime;
    /// use soma_time::time_locale::TimeLocale;
    /// assert_eq!(gmtime(0).format_clock(b"%a", TimeLocale::POSIX), b"Thu");
    /// ```
    pub const POSIX: Self = Self(Locale::POSIX);

    /// Wraps a locale selected from the static LC_TIME tables.
    #[cfg(test)]
    pub(crate) fn new(locale: Locale) -> Self {
        Self(locale)
    }

    /// Returns the captured locale selection for table lookup.
    pub(crate) fn into_inner(self) -> Locale {
        self.0
    }

    /// Mirrors `setlocale(LC_TIME, "")`: the first nonempty environment category wins.
    /// Removes the encoding suffix but preserves an @ modifier; missing or unknown names select POSIX.
    ///
    /// ```
    /// use soma_time::conversion::gmtime;
    /// use soma_time::time_locale::TimeLocale;
    /// let locale = TimeLocale::from_environment();
    /// assert_eq!(gmtime(0).format_clock(b"%H:%M", locale), b"00:00");
    /// ```
    pub fn from_environment() -> Self {
        let name = ["LC_ALL", "LC_TIME", "LANG"]
            .into_iter()
            .find_map(|key| {
                env::var(key)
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
            .expect("split yields at least one piece");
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
