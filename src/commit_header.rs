//! The selected commit's expandable subject, body, author and ref badges.
use crate::history::icon;
use chrono::{DateTime, Local};
use gitwave_core::domain::history::{CommitDetails, CommitRef, CommitRefKind};
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};
use std::sync::{OnceLock, RwLock};

static STORED_LANGUAGE: RwLock<Option<&'static str>> = RwLock::new(None);

pub(crate) fn prefers_chinese(language: Option<&str>, system_chinese: bool) -> bool {
    match language {
        Some("zh-CN") => true,
        Some("en") => false,
        _ => system_chinese,
    }
}

pub(crate) fn use_stored_ui_language(language: Option<&str>) {
    let value = match language {
        Some("zh-CN") => Some("zh-CN"),
        Some("en") => Some("en"),
        _ => None,
    };
    *STORED_LANGUAGE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

pub(crate) fn chinese_ui() -> bool {
    static CHINESE: OnceLock<bool> = OnceLock::new();
    let system = *CHINESE.get_or_init(|| {
        sys_locale::get_locales()
            .find_map(|tag| {
                if tag.to_ascii_lowercase().starts_with("zh") {
                    Some(true)
                } else if tag == "en" {
                    Some(false)
                } else {
                    None
                }
            })
            .unwrap_or(false)
    });
    let stored = *STORED_LANGUAGE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    prefers_chinese(stored, system)
}

pub fn header(
    details: &CommitDetails,
    refs: &[CommitRef],
    current_branch: Option<&str>,
    expanded: bool,
    actions: impl IntoElement,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (subject, body) = details
        .message_full
        .split_once('\n')
        .unwrap_or((&details.message_full, ""));
    let subject = subject.to_owned();
    let body = body.trim().to_owned();
    let date = DateTime::from_timestamp(details.time, 0)
        .map(|d| {
            d.with_timezone(&Local)
                .format(if chinese_ui() {
                    "%Y年%-m月%-d日 %H:%M"
                } else {
                    "%b %-d, %Y, %I:%M %p"
                })
                .to_string()
        })
        .unwrap_or_default();
    let sha = details.sha.clone();
    let email = details.author_email.clone();
    let mut metadata = div()
        .mt_1()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .gap_y_1()
        .text_size(px(11.))
        .text_color(rgb(crate::palette::text_muted()))
        .child(
            div()
                .id("full-commit-sha")
                .tooltip(move |w, cx| Tooltip::new(sha.clone()).build(w, cx))
                .font(crate::fonts::mono())
                .child(details.sha.chars().take(7).collect::<String>()),
        )
        .child(
            div()
                .id("commit-author")
                .tooltip(move |w, cx| Tooltip::new(email.clone()).build(w, cx))
                .min_w_0()
                .truncate()
                .text_color(rgb(crate::palette::text_secondary()))
                .child(details.author.clone()),
        )
        .child("·")
        .child(date);
    let mut badges = div()
        .id("commit-refs")
        .max_h(px(48.))
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .overflow_y_scroll();
    for r in refs
        .iter()
        .filter(|r| r.kind != CommitRefKind::Tag)
        .chain(refs.iter().filter(|r| r.kind == CommitRefKind::Tag))
    {
        badges = badges.child(crate::refs::badge(
            r,
            false,
            false,
            r.kind == CommitRefKind::LocalBranch && current_branch == Some(r.name.as_str()),
        ));
    }
    if !refs.is_empty() {
        metadata = metadata.child(badges);
    }
    let title = div()
        .id("expand-commit-message")
        .role(Role::Button)
        .aria_label(if expanded {
            "Collapse commit message"
        } else {
            "Expand commit message"
        })
        .aria_expanded(expanded)
        .focusable()
        .tab_stop(true)
        .flex_1()
        .min_w_0()
        .flex()
        .gap(px(6.))
        .items_start()
        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
        .child(div().mt(px(2.)).child(icon(
            if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            },
            14.,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .when(!expanded, |d| d.truncate())
                .child(subject),
        )
        .on_click(toggle);
    div()
        .id("commit-info")
        .max_h(relative(0.45))
        .flex_none()
        .min_h_0()
        .overflow_y_scroll()
        .px_3()
        .py(px(6.))
        .border_b_1()
        .border_color(rgb(crate::palette::border()))
        .bg(rgb(crate::palette::elevated()))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(title)
                .child(actions),
        )
        .when(expanded && !body.is_empty(), |d| {
            d.child(
                div()
                    .mt_1()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(body),
            )
        })
        .child(metadata)
}

#[cfg(test)]
mod tests {
    use super::prefers_chinese;

    #[test]
    fn an_explicit_ui_language_wins_over_the_system() {
        assert!(prefers_chinese(Some("zh-CN"), false));
        assert!(!prefers_chinese(Some("en"), true));
        assert!(prefers_chinese(None, true));
        assert!(!prefers_chinese(Some("zh"), false));
    }
}
