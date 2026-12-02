//! Relative History labels and localized dates and timestamps.
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use icu_datetime::{
    DateTimeFormatter, DateTimeFormatterPreferences,
    fieldsets::{YMD, YMDT},
    input::{Date, DateTime as IcuDateTime, Time},
    options::YearStyle,
};
use icu_locale_core::{Locale, preferences::extensions::unicode::keywords::CalendarAlgorithm};
use std::{cell::RefCell, collections::HashMap};

fn date_preferences(mut locale: Locale) -> DateTimeFormatterPreferences {
    icu_locale::LocaleCanonicalizer::new_common().canonicalize(&mut locale);
    let mut preferences = DateTimeFormatterPreferences::from(locale);
    // ICU4X has Gregorian date patterns and otherwise falls back to the region's calendar for ISO.
    if preferences.calendar_algorithm == Some(CalendarAlgorithm::Iso8601) {
        preferences.calendar_algorithm = Some(CalendarAlgorithm::Gregory);
    }
    preferences
}

fn date_formatter(locale: Locale) -> DateTimeFormatter<YMD> {
    DateTimeFormatter::try_new(
        date_preferences(locale),
        YMD::short().with_year_style(YearStyle::Full),
    )
    .expect("compiled ICU date data")
}

fn format_date(formatter: &DateTimeFormatter<YMD>, date: NaiveDate) -> String {
    Date::try_new_iso(date.year(), date.month() as u8, date.day() as u8)
        .map(|iso| formatter.format(&iso).to_string())
        .unwrap_or_default()
}

thread_local! {
    static FORMATTER: DateTimeFormatter<YMD> =
        date_formatter(crate::locale::system().unwrap_or(icu_locale_core::locale!("en-US")));
    static TIMESTAMP: DateTimeFormatter<YMDT> = DateTimeFormatter::try_new(
        date_preferences(crate::locale::system().unwrap_or(icu_locale_core::locale!("en-US"))),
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
        let label = FORMATTER.with(|formatter| format_date(formatter, date));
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
    fn absolute_dates_follow_the_icu_locale_and_calendar() {
        let date = chrono::NaiveDate::from_ymd_opt(2024, 3, 2).unwrap();
        for (locale, expected) in [
            ("en-US", "3/2/2024"),
            ("en-GB", "02/03/2024"),
            ("zh-CN", "2024/3/2"),
            ("th-TH-u-ca-buddhist", "2/3/2567"),
        ] {
            let formatter = super::date_formatter(locale.parse().unwrap());
            assert_eq!(super::format_date(&formatter, date), expected, "{locale}");
        }
    }
    #[test]
    fn absolute_dates_honor_locale_aliases_and_explicit_iso_calendar() {
        let date = chrono::NaiveDate::from_ymd_opt(2024, 3, 2).unwrap();
        let format = |locale: &str| {
            super::format_date(&super::date_formatter(locale.parse().unwrap()), date)
        };
        for (locale, equivalent) in [
            ("iw-IL", "he-IL"),
            ("in-ID", "id-ID"),
            ("th-TH-u-ca-iso8601", "th-TH-u-ca-gregory"),
            ("fa-IR-u-ca-iso8601", "fa-IR-u-ca-gregory"),
        ] {
            assert_eq!(format(locale), format(equivalent), "{locale}");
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
