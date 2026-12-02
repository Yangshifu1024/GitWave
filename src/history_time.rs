//! History metadata labels matching the thresholds in src/lib/commitTime.ts.
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use icu_calendar::{AnyCalendarKind, Gregorian, cal::Persian};
use icu_datetime::{
    DateTimeFormatter,
    fieldsets::{YMD, YMDT},
    input::{Date, DateTime as IcuDateTime, Time},
    options::YearStyle,
    pattern::{DateTimePattern, FixedCalendarDateTimeNames},
};
use icu_locale_core::{Locale, extensions::unicode::key};
use std::{cell::RefCell, collections::HashMap};
use writeable::TryWriteable;

enum NumericDate {
    Gregorian(FixedCalendarDateTimeNames<Gregorian, YMD>, DateTimePattern),
    Persian(FixedCalendarDateTimeNames<Persian, YMD>, DateTimePattern),
    Calendar(DateTimeFormatter<YMD>),
}

#[derive(Clone, Copy)]
struct DateProfile {
    gregorian: &'static str,
    digits: &'static str,
    calendar: &'static str,
    persian: &'static str,
    explicit_persian: &'static str,
}

fn numeric_profile(locale: &Locale) -> Option<DateProfile> {
    const PATTERNS: &str = include_str!("../assets/history-dates/patterns.tsv");
    let find = |tag: &str| {
        PATTERNS.lines().find_map(|line| {
            let mut fields = line.splitn(6, '\t');
            let profile = DateProfile {
                gregorian: fields.next()?,
                digits: fields.next()?,
                calendar: fields.next()?,
                persian: fields.next()?,
                explicit_persian: fields.next()?,
            };
            fields
                .next()?
                .split_ascii_whitespace()
                .any(|t| t == tag)
                .then_some(profile)
        })
    };
    let id = &locale.id;
    let mut base = id.clone();
    base.variants.clear();
    find(&id.to_string())
        .or_else(|| find(&base.to_string()))
        .or_else(|| {
            id.region
                .and_then(|r| find(&format!("{}-{r}", id.language)))
        })
        .or_else(|| {
            id.script
                .and_then(|s| find(&format!("{}-{s}", id.language)))
        })
        .or_else(|| find(id.language.as_str()))
}

impl NumericDate {
    fn new(mut locale: Locale) -> Self {
        icu_locale::LocaleCanonicalizer::new_common().canonicalize(&mut locale);
        let profile = numeric_profile(&locale);
        let keywords = &mut locale.extensions.unicode.keywords;
        let explicit_calendar = keywords.get(&key!("ca")).map(|v| v.to_string());
        let iso = explicit_calendar.as_deref() == Some("iso8601");
        if let Some(profile) = profile {
            let mut supported = include_str!("../assets/history-dates/keywords.tsv").lines();
            for (key, default) in [(key!("ca"), profile.calendar), (key!("nu"), profile.digits)] {
                let allowed = supported.next().expect("reference keyword list");
                let valid = keywords.get(&key).is_some_and(|value| {
                    let value = value.to_string();
                    allowed.split_ascii_whitespace().any(|k| k == value)
                });
                if !valid && let Ok(value) = default.parse() {
                    keywords.set(key, value);
                }
            }
        }
        // ICU4X can resolve ISO to the locale's default calendar. ISO uses Gregorian years.
        if iso {
            keywords.set(key!("ca"), "gregory".parse().expect("valid calendar"));
        }
        let prefs = locale.into();
        let calendar =
            DateTimeFormatter::try_new(prefs, YMD::short().with_year_style(YearStyle::Full))
                .expect("compiled ICU date data");
        match calendar.calendar().kind() {
            AnyCalendarKind::Gregorian => {
                let pattern = if iso {
                    Some("y-MM-dd")
                } else {
                    profile.map(|p| p.gregorian)
                };
                if let Some(pattern) = pattern.and_then(|p| p.parse::<DateTimePattern>().ok())
                    && let Ok(mut names) = FixedCalendarDateTimeNames::try_new(prefs)
                    && names.include_for_pattern(&pattern).is_ok()
                {
                    return Self::Gregorian(names, pattern);
                }
            }
            AnyCalendarKind::Persian => {
                if let Some(pattern) = profile
                    .map(|p| {
                        if explicit_calendar.as_deref() == Some("persian") {
                            p.explicit_persian
                        } else {
                            p.persian
                        }
                    })
                    .filter(|pattern| *pattern != "-")
                    .and_then(|pattern| pattern.parse::<DateTimePattern>().ok())
                    && let Ok(mut names) = FixedCalendarDateTimeNames::try_new(prefs)
                    && names.include_for_pattern(&pattern).is_ok()
                {
                    return Self::Persian(names, pattern);
                }
            }
            _ => {}
        }
        Self::Calendar(calendar)
    }

    fn format(&self, date: NaiveDate) -> String {
        let (y, m, d) = (date.year(), date.month() as u8, date.day() as u8);
        let Ok(iso) = Date::try_new_iso(y, m, d) else {
            return String::new();
        };
        let formatted = match self {
            Self::Gregorian(names, pattern) => names
                .with_pattern_unchecked(pattern)
                .format(&iso.to_calendar(Gregorian)),
            Self::Persian(names, pattern) => names
                .with_pattern_unchecked(pattern)
                .format(&iso.to_calendar(Persian::new())),
            Self::Calendar(fmt) => return fmt.format(&iso).to_string(),
        };
        formatted
            .try_write_to_string()
            .unwrap_or_else(|(_, partial)| partial)
            .into_owned()
    }
}

thread_local! {
    static FORMATTER: NumericDate = NumericDate::new(crate::locale::system().unwrap_or(icu_locale_core::locale!("en-US")));
    static TIMESTAMP: DateTimeFormatter<YMDT> = DateTimeFormatter::try_new(
        crate::locale::system().unwrap_or(icu_locale_core::locale!("en-US")).into(),
        YMD::short().with_year_style(YearStyle::Full).with_time_hms(),
    ).expect("compiled ICU date and time data");
    static DATES: RefCell<HashMap<NaiveDate, String>> = RefCell::default();
}

pub fn absolute_timestamp(timestamp: i64) -> Option<String> {
    let local = DateTime::from_timestamp(timestamp, 0)?.with_timezone(&Local);
    let date = Date::try_new_iso(local.year(), local.month() as u8, local.day() as u8).ok()?;
    let time = Time::try_new(
        local.hour() as u8,
        local.minute() as u8,
        local.second() as u8,
        0,
    )
    .ok()?;
    Some(TIMESTAMP.with(|formatter| formatter.format(&IcuDateTime { date, time }).to_string()))
}

fn absolute_date(date: NaiveDate) -> String {
    DATES.with_borrow_mut(|cache| {
        if let Some(label) = cache.get(&date) {
            return label.clone();
        }
        if cache.len() >= 512 {
            cache.clear();
        }
        let label = FORMATTER.with(|fmt| fmt.format(date));
        cache.insert(date, label.clone());
        label
    })
}

pub fn label(timestamp: i64, now: i64, chinese: bool) -> String {
    let elapsed = now.saturating_sub(timestamp);
    let (n, unit) = match elapsed {
        ..60 => return if chinese { "刚刚" } else { "just now" }.into(),
        60..3600 => (elapsed / 60, if chinese { " 分钟前" } else { "m ago" }),
        3600..86400 => (elapsed / 3600, if chinese { " 小时前" } else { "h ago" }),
        86400..604800 => (elapsed / 86400, if chinese { " 天前" } else { "d ago" }),
        _ => {
            return DateTime::from_timestamp(timestamp, 0)
                .map(|d| absolute_date(d.with_timezone(&Local).date_naive()))
                .unwrap_or_default();
        }
    };
    format!("{n}{unit}")
}

#[cfg(test)]
mod tests {
    use super::label;
    #[test]
    fn numeric_dates_follow_the_web_patterns_and_local_calendar() {
        let date = chrono::NaiveDate::from_ymd_opt(2024, 3, 2).unwrap();
        for (locale, expected) in [
            ("de-DE", "2.3.2024"),
            ("ckb-IR", "١٢/١٢/١٤٠٢"),
            ("ps-AF", "AP ۱۴۰۲-۱۲-۱۲"),
            ("uz-AF", "۱۴۰۲-۱۲-۱۲"),
            ("en-US-u-ca-iso8601", "2024-03-02"),
            ("th-TH-u-ca-iso8601", "2024-03-02"),
            ("ckb-IR-u-ca-iso8601", "٢٠٢٤-٠٣-٠٢"),
            ("de-DE-u-ca-persian", "12.12.1402 AP"),
            ("my-u-ca-persian-nu-latn", "AP 12/12/1402"),
            ("uz-AF-u-ca-persian", "AP ۱۴۰۲-۱۲-۱۲"),
            ("bn-IN-u-nu-roman", "২/৩/২০২৪"),
            ("lrc-u-ca-foobar", "AP ۱۴۰۲-۱۲-۱۲"),
            ("iw-IL", "2.3.2024"),
            ("in-ID", "2/3/2024"),
            ("mo", "02.03.2024"),
            ("en-Latn-GB-oxendict", "3/2/2024"),
            ("bn-IN", "২/৩/২০২৪"),
            ("ar-EG-u-nu-latn", "2‏/3‏/2024"),
            ("en-US", "3/2/2024"),
            ("en-GB", "02/03/2024"),
            ("zh-CN", "2024/3/2"),
            ("th-TH", "2/3/2567"),
            ("ar-EG", "٢‏/٣‏/٢٠٢٤"),
        ] {
            assert_eq!(
                super::NumericDate::new(locale.parse().unwrap()).format(date),
                expected,
                "{locale}"
            );
        }
    }
    #[test]
    fn relative_thresholds_follow_the_original_workbench() {
        let now = 1_730_000_000;
        for (elapsed, en, zh) in [
            (-90, "just now", "刚刚"),
            (59, "just now", "刚刚"),
            (60, "1m ago", "1 分钟前"),
            (3599, "59m ago", "59 分钟前"),
            (3600, "1h ago", "1 小时前"),
            (86399, "23h ago", "23 小时前"),
            (86400, "1d ago", "1 天前"),
            (604799, "6d ago", "6 天前"),
        ] {
            assert_eq!(label(now - elapsed, now, false), en);
            assert_eq!(label(now - elapsed, now, true), zh);
        }
        let date = label(now - 604800, now, false);
        let local_day = chrono::DateTime::from_timestamp(now - 604800, 0)
            .unwrap()
            .with_timezone(&chrono::Local)
            .date_naive();
        assert_eq!(date, super::absolute_date(local_day));
        assert_eq!(date, label(now - 604800, now, true));
    }
}
