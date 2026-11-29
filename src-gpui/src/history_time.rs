//! History metadata labels matching the thresholds in src/lib/commitTime.ts.
use chrono::{DateTime, Datelike, Local, NaiveDate};
use icu_datetime::{DateTimeFormatter, fieldsets::YMD, input::Date, options::YearStyle};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static FORMATTER: DateTimeFormatter<YMD> = DateTimeFormatter::try_new(
        crate::locale::system().map(Into::into).unwrap_or_default(),
        YMD::short().with_year_style(YearStyle::Full),
    ).expect("compiled ICU date data");
    static DATES: RefCell<HashMap<NaiveDate, String>> = RefCell::default();
}

fn absolute_date(date: NaiveDate) -> String {
    DATES.with_borrow_mut(|cache| {
        if let Some(label) = cache.get(&date) {
            return label.clone();
        }
        if cache.len() >= 512 {
            cache.clear();
        }
        let label = Date::try_new_iso(date.year(), date.month() as u8, date.day() as u8)
            .map(|d| FORMATTER.with(|fmt| fmt.format(&d).to_string()))
            .unwrap_or_default();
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
