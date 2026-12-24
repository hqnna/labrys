//! Locale-aware numbers, dates and relative times: the original's `useFormatNumber`,
//! `useCompactNumber`, `useFormatDateTime` and `useRelativeTime` (`Intl.*` there, ICU4X here).

use std::sync::{Arc, LazyLock, OnceLock};

use chrono::{DateTime, Datelike as _, Local, Timelike as _, Utc};
use fixed_decimal::FloatPrecision;
use fluent_bundle::types::FluentNumber;
use icu_datetime::DateTimeFormatter;
use icu_datetime::fieldsets::{YM, YMD, YMDT};
use icu_datetime::options::TimePrecision;
use icu_decimal::input::Decimal;
use icu_decimal::{CompactDecimalFormatter, DecimalFormatter};
use icu_experimental::dimension::units::categorized_formatter::CategorizedFormatter;
use icu_experimental::dimension::units::options::{UnitsFormatterOptions, Width};
use icu_experimental::dimension::percent::formatter::PercentFormatter;
use icu_experimental::measure::category::Duration;
use icu_experimental::relativetime::options::Numeric;
use icu_experimental::relativetime::{RelativeTimeFormatter, RelativeTimeFormatterOptions};
use icu_locale_core::Locale as IcuLocale;
use parking_lot::RwLock;

/// `Intl.DateTimeFormat` presets the original uses.
#[derive(Clone, Copy)]
pub enum DateStyle {
    /// `{ dateStyle: 'long' }`: "December 24, 2026".
    Long,
    /// `{ dateStyle: 'medium' }`: "Dec 24, 2026".
    Medium,
    /// `{ dateStyle: 'long', timeStyle: 'short' }`: "December 24, 2026 at 1:25 PM".
    LongWithTime,
    /// `{ dateStyle: 'medium', timeStyle: 'short' }`: "Dec 24, 2026, 1:25 PM".
    MediumWithTime,
    /// `{ dateStyle: 'short', timeStyle: 'short' }`: "12/24/26, 1:25 PM".
    ShortWithTime,
    /// `{ month: 'long', year: 'numeric' }`: "December 2026".
    MonthYear,
}

enum DateFormatter {
    Month(DateTimeFormatter<YM>),
    Date(DateTimeFormatter<YMD>),
    DateTime(DateTimeFormatter<YMDT>),
}

/// The formatters of one locale, made on first use.
struct Formatters {
    code: Arc<str>,
    icu: IcuLocale,
    decimal: Option<DecimalFormatter>,
    compact: OnceLock<Option<CompactDecimalFormatter>>,
    relative: [OnceLock<Option<[RelativeTimeFormatter; 7]>>; 2],
    dates: [OnceLock<Option<DateFormatter>>; 6],
    durations: OnceLock<Option<[CategorizedFormatter<Duration>; 3]>>,
    percent: OnceLock<Option<PercentFormatter<DecimalFormatter>>>,
}

static ACTIVE: LazyLock<RwLock<Option<Arc<Formatters>>>> = LazyLock::new(|| RwLock::new(None));

fn current() -> Arc<Formatters> {
    let code = super::current_code();
    if let Some(formatters) = ACTIVE.read().as_ref().filter(|f| f.code == code) {
        return formatters.clone();
    }
    let formatters = Arc::new(Formatters::new(code));
    *ACTIVE.write() = Some(formatters.clone());
    formatters
}

/// Formatters for the operating system's locale (`LC_ALL`, `LC_NUMERIC` or `LANG`), which the
/// original's `Intl.*(undefined, ..)` calls use instead of the app language.
fn system() -> &'static Formatters {
    static SYSTEM: LazyLock<Formatters> = LazyLock::new(|| {
        let env = ["LC_ALL", "LC_NUMERIC", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()));
        let code = env
            .map(|value| value.split(['.', '@']).next().unwrap_or_default().replace('_', "-"))
            .filter(|code| !matches!(code.as_str(), "" | "C" | "POSIX") && code.parse::<IcuLocale>().is_ok())
            .unwrap_or_else(|| "en-US".to_string());
        Formatters::new(code.into())
    });
    &SYSTEM
}

/// Drops the cached formatters after a locale switch.
pub(super) fn reset() {
    *ACTIVE.write() = None;
}

fn decimal(n: f64, min_fraction_digits: i16, max_fraction_digits: i16) -> Option<Decimal> {
    let mut d = Decimal::try_from_f64(n, FloatPrecision::RoundTrip).ok()?;
    d.round(-max_fraction_digits);
    d.absolute.trim_end();
    d.absolute.pad_end(-min_fraction_digits);
    Some(d)
}

fn plain_number(n: f64) -> String {
    if n.fract() == 0. && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}

impl Formatters {
    fn new(code: Arc<str>) -> Self {
        let icu: IcuLocale = code.parse().unwrap_or(icu_locale_core::locale!("en-US"));
        Formatters {
            code,
            decimal: DecimalFormatter::try_new((&icu).into(), Default::default()).ok(),
            icu,
            compact: OnceLock::new(),
            relative: Default::default(),
            dates: Default::default(),
            durations: OnceLock::new(),
            percent: OnceLock::new(),
        }
    }

    fn format_decimal(&self, n: f64, min_fraction_digits: i16, max_fraction_digits: i16) -> String {
        match (&self.decimal, decimal(n, min_fraction_digits, max_fraction_digits)) {
            (Some(formatter), Some(d)) => formatter.format(&d).to_string(),
            _ => plain_number(n),
        }
    }

    fn format_compact(&self, n: f64, short: bool) -> String {
        if n.abs() < if short { 1_000. } else { 10_000. } {
            return self.format_decimal(n, 0, 3);
        }
        let digits = if short || n.abs() < 1_000_000. { 1 } else { 2 };
        let formatter = self
            .compact
            .get_or_init(|| CompactDecimalFormatter::try_new_short((&self.icu).into(), Default::default()).ok());
        let Some(formatter) = formatter else { return self.format_decimal(n, 0, 3) };
        let magnitude = n.abs().log10().floor() as i16;
        let exponent = formatter.compact_exponent_for_magnitude(magnitude);
        let Some(significand) = decimal(n / 10f64.powi(exponent as i32), 0, digits) else {
            return self.format_decimal(n, 0, 3);
        };
        match formatter.format_with_exponent(&significand, exponent) {
            Ok(formatted) => formatted.to_string(),
            Err(_) => formatter.format(&significand).to_string(),
        }
    }

    fn relative(&self, value: i64, unit: usize, narrow: bool) -> String {
        let formatters = self.relative[usize::from(narrow)].get_or_init(|| {
            let prefs = (&self.icu).into();
            let mut options = RelativeTimeFormatterOptions::default();
            // `numeric: 'always'` in the original's locale list.
            let always = matches!(&*self.code, "it-IT" | "ru-RU");
            options.numeric = Some(if always { Numeric::Always } else { Numeric::Auto });
            Some(if narrow {
                [
                    RelativeTimeFormatter::try_new_narrow_second(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_minute(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_hour(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_day(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_week(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_month(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_narrow_year(prefs, options).ok()?,
                ]
            } else {
                [
                    RelativeTimeFormatter::try_new_long_second(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_minute(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_hour(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_day(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_week(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_month(prefs, options).ok()?,
                    RelativeTimeFormatter::try_new_long_year(prefs, options).ok()?,
                ]
            })
        });
        match formatters {
            Some(formatters) => formatters[unit].format(Decimal::from(value)).to_string(),
            None => value.to_string(),
        }
    }

    fn format_date(&self, time: DateTime<Utc>, style: DateStyle) -> String {
        let formatter = self.dates[style as usize].get_or_init(|| {
            let prefs = (&self.icu).into();
            let minutes = TimePrecision::Minute;
            Some(match style {
                DateStyle::Long => DateFormatter::Date(DateTimeFormatter::try_new(prefs, YMD::long()).ok()?),
                DateStyle::Medium => DateFormatter::Date(DateTimeFormatter::try_new(prefs, YMD::medium()).ok()?),
                DateStyle::LongWithTime => DateFormatter::DateTime(
                    DateTimeFormatter::try_new(prefs, YMDT::long().with_time_precision(minutes)).ok()?,
                ),
                DateStyle::MediumWithTime => DateFormatter::DateTime(
                    DateTimeFormatter::try_new(prefs, YMDT::medium().with_time_precision(minutes)).ok()?,
                ),
                DateStyle::ShortWithTime => DateFormatter::DateTime(
                    DateTimeFormatter::try_new(prefs, YMDT::short().with_time_precision(minutes)).ok()?,
                ),
                DateStyle::MonthYear => DateFormatter::Month(DateTimeFormatter::try_new(prefs, YM::long()).ok()?),
            })
        });
        let local = time.with_timezone(&Local);
        let date = icu_calendar::Date::try_new_iso(local.year(), local.month() as u8, local.day() as u8);
        let clock = icu_time::Time::try_new(local.hour() as u8, local.minute() as u8, local.second() as u8, 0);
        match (formatter, date, clock) {
            (Some(DateFormatter::Month(f)), Ok(date), _) => f.format(&date).to_string(),
            (Some(DateFormatter::Date(f)), Ok(date), _) => f.format(&date).to_string(),
            (Some(DateFormatter::DateTime(f)), Ok(date), Ok(time)) => {
                f.format(&icu_time::DateTime { date, time }).to_string()
            }
            _ => local.format("%Y-%m-%d %H:%M").to_string(),
        }
    }
}

/// How a number placeable in a message is shown: `Intl.NumberFormat(locale)` like FormatJS does
/// for `{count}` and `{count, number}`.
pub(super) fn format_fluent_number(n: &FluentNumber) -> String {
    let min = n.options.minimum_fraction_digits.unwrap_or(0) as i16;
    let max = n.options.maximum_fraction_digits.map_or(3, |max| max as i16).max(min);
    current().format_decimal(n.value, min, max)
}

/// `useFormatNumber()`: "1,234,567" in the active locale.
pub fn format_number(n: impl Into<f64>) -> String {
    current().format_decimal(n.into(), 0, 3)
}

/// `useCompactNumber().formatCompactNumber`: plain below 10,000, then "12.3K" / "1.23M".
pub fn format_compact(n: impl Into<f64>) -> String {
    current().format_compact(n.into(), false)
}

/// `PageHeaderMetadataNumberItem`'s `Intl.NumberFormat(undefined, { notation: 'compact',
/// maximumFractionDigits: 1 })`: "20.4M", "5.2K", in the system locale.
pub fn format_compact_system(n: impl Into<f64>) -> String {
    system().format_compact(n.into(), true)
}

/// `useFormatDateTime(options)(date)`.
pub fn format_date(time: DateTime<Utc>, style: DateStyle) -> String {
    current().format_date(time, style)
}

/// `Intl.NumberFormat(locale, { minimumFractionDigits: d, maximumFractionDigits: d })`.
pub fn format_number_fixed(n: impl Into<f64>, decimals: u8) -> String {
    current().format_decimal(n.into(), decimals as i16, decimals as i16)
}

/// `Intl.NumberFormat(locale, { style: 'percent' })` of `fraction` (0–1): "42%", "42 %", "%42".
pub fn format_percent(fraction: f64) -> String {
    let formatters = current();
    let value = (fraction * 100.).round() as i64;
    let percent = formatters
        .percent
        .get_or_init(|| PercentFormatter::try_new((&formatters.icu).into(), Default::default()).ok());
    match percent {
        Some(percent) => percent.format(&Decimal::from(value)).to_string(),
        None => format!("{value}%"),
    }
}

/// Units of [`format_duration_narrow`].
#[derive(Clone, Copy)]
pub enum DurationUnit {
    Second,
    Minute,
    Hour,
}

/// `Intl.NumberFormat(locale, { style: 'unit', unit, unitDisplay: 'narrow' })`: "5s", "3m", "1h".
pub fn format_duration_narrow(value: u64, unit: DurationUnit) -> String {
    let formatters = current();
    let durations = formatters.durations.get_or_init(|| {
        let prefs = (&formatters.icu).into();
        let options: UnitsFormatterOptions = Width::Narrow.into();
        Some([
            CategorizedFormatter::try_new_core(prefs, Duration::second(), options).ok()?,
            CategorizedFormatter::try_new_core(prefs, Duration::minute(), options).ok()?,
            CategorizedFormatter::try_new_core(prefs, Duration::hour(), options).ok()?,
        ])
    });
    match durations {
        Some(durations) => durations[unit as usize].format_fixed_decimal(&Decimal::from(value)).to_string(),
        None => format!("{value}{}", ["s", "m", "h"][unit as usize]),
    }
}

/// `useRelativeTime()` (`formatRelativeTime` in `how-ago.ts`): "5 minutes ago", "yesterday";
/// `narrow` is `useRelativeTime({ style: 'narrow' })`: "5m ago".
pub fn relative_time(time: DateTime<Utc>, narrow: bool) -> String {
    let diff = (time - Utc::now()).num_milliseconds() as f64;
    let seconds = (diff / 1000.).round() as i64;
    let minutes = (diff / 60_000.).round() as i64;
    let hours = (diff / 3_600_000.).round() as i64;
    let days = (diff / 86_400_000.).trunc() as i64;
    let weeks = (diff / 604_800_000.).trunc() as i64;
    let months = (diff / 2_629_746_000.).trunc() as i64;
    let years = (diff / 31_556_952_000.).trunc() as i64;
    let formatters = current();
    if seconds.abs() < 60 {
        formatters.relative(seconds, 0, narrow)
    } else if minutes.abs() < 60 {
        formatters.relative(minutes, 1, narrow)
    } else if hours.abs() < 48 {
        formatters.relative(hours, 2, narrow)
    } else if months.abs() < 1 {
        formatters.relative(days, 3, narrow)
    } else if months.abs() < 3 {
        formatters.relative(weeks, 4, narrow)
    } else if months.abs() < 24 {
        formatters.relative(months, 5, narrow)
    } else {
        formatters.relative(years, 6, narrow)
    }
}

/// `useFormatBytes()(bytes, decimals)`: "1.5 MiB", rounded to `decimals` and shown like
/// `{count, number}` (so trailing zeros go).
pub fn format_bytes(bytes: u64, decimals: i32) -> String {
    if bytes == 0 {
        return fl!("format-bytes-0", count = 0);
    }
    let exponent = ((bytes as f64).ln() / 1024f64.ln()).floor().clamp(0., 4.) as i32;
    let scale = 10f64.powi(decimals);
    let count = (bytes as f64 / 1024f64.powi(exponent) * scale).round() / scale;
    match exponent {
        0 => fl!("format-bytes-0", count = count),
        1 => fl!("format-bytes-1", count = count),
        2 => fl!("format-bytes-2", count = count),
        3 => fl!("format-bytes-3", count = count),
        _ => fl!("format-bytes-4", count = count),
    }
}

/// `Intl.ListFormat(locale, { type: 'conjunction' })`: "a, b, and c".
pub fn format_list(items: &[String]) -> String {
    let formatters = current();
    match icu_list::ListFormatter::try_new_and((&formatters.icu).into(), Default::default()) {
        Ok(list) => list.format(items.iter().map(String::as_str)).to_string(),
        Err(_) => items.join(", "),
    }
}
