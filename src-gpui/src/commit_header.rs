//! The selected commit's expandable subject, body, author and ref badges.
use crate::history::icon;
use chrono::{DateTime, Local};
use gitwave_core::domain::history::{CommitDetails, CommitRef, CommitRefKind};
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};
use std::sync::OnceLock;

fn chinese_ui() -> bool {
    static CHINESE: OnceLock<bool> = OnceLock::new();
    *CHINESE.get_or_init(|| {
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
    })
}

pub fn header(
    details: &CommitDetails,
    refs: &[CommitRef],
    current_branch: Option<&str>,
    expanded: bool,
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
        .text_color(rgb(0x85858b))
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
                .text_color(rgb(0x55555b))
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
        badges = badges.child(badge(
            r,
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
        .w_full()
        .min_w_0()
        .flex()
        .gap(px(6.))
        .items_start()
        .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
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
        .border_color(rgb(0xdbdbdd))
        .bg(rgb(0xf4f4f5))
        .child(title)
        .when(expanded && !body.is_empty(), |d| {
            d.child(
                div()
                    .mt_1()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(rgb(0x55555b))
                    .child(body),
            )
        })
        .child(metadata)
}

fn badge(r: &CommitRef, current: bool) -> impl IntoElement + use<> {
    let symbol = match r.kind {
        CommitRefKind::Tag => "tag",
        CommitRefKind::LocalBranch => "git-branch",
        CommitRefKind::RemoteBranch => "circle",
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .line_height(px(11.))
        .rounded(px(4.))
        .px(px(6.))
        .py(px(2.))
        .bg(if current {
            rgba(0x0485f71a)
        } else {
            rgba(0x85858b0d)
        })
        .text_color(if current {
            rgb(0x0485f7)
        } else {
            rgb(0x55555b)
        })
        .when(current, |d| d.font_weight(FontWeight::MEDIUM))
        .child(
            svg()
                .path(format!("icons/{symbol}.svg"))
                .size(px(11.))
                .text_color(if current {
                    rgb(0x0485f7)
                } else {
                    rgb(0x55555b)
                }),
        )
        .child(r.name.clone())
}
