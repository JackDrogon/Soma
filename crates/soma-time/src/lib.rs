//! C-compatible calendar conversion and locale-aware strftime formatting.

pub mod calendar;
pub mod conversion;
mod era;
mod formatter;
mod lc_time;
mod spec;
/// Startup LC_TIME selection and access to locale-specific names and templates.
pub mod time_locale;
mod time_writer;
